import assert from 'node:assert/strict'
import test, { type TestContext } from 'node:test'
import { Window } from 'happy-dom'
import { act, createElement } from 'react'
import { createRoot } from 'react-dom/client'
import { status } from '../src/chats.ts'
import type { ChatIndex } from '../src/chatIndex.ts'
import index from './chat-index.json' with { type: 'json' }
import type { HistoryPage, Settings } from '../src/desktop.ts'
import { useWorkspaceChats, type WorkspaceDesktop } from '../src/useWorkspaceChats.ts'

const workspaces = [{ id: 'a', path: '/A' }, { id: 'b', path: '/B' }]
const saved = (selected: string): Settings => ({ selected, workspaces, providers: [] })

async function mount(t: TestContext, overrides: Partial<WorkspaceDesktop>) {
  const window = new Window()
  Object.assign(globalThis, { window, document: window.document, IS_REACT_ACT_ENVIRONMENT: true })
  const root = createRoot(document.createElement('div'))
  const focus = t.mock.fn()
  const host = {
    settings: async () => saved('a'),
    selectWorkspace: async (id: string) => saved(id),
    pickWorkspace: async () => null,
    loadChats: async () => ({ chats: [] }),
    saveChats: async () => {},
    listThreads: async () => ({ threads: [], nextCursor: null }),
    history: async () => ({ turns: [], nextCursor: null }),
    beforeClose: async () => () => {},
    stop: async () => {},
    send: async () => assert.fail('unexpected send'),
    ...overrides,
  }
  let current: ReturnType<typeof useWorkspaceChats>
  function Probe({ ready }: { ready: boolean }) {
    current = useWorkspaceChats(ready, focus, host)
    return null
  }
  t.after(async () => {
    await act(() => root.unmount())
    await window.happyDOM.close()
  })
  const connect = async (ready: boolean) => { await act(async () => root.render(createElement(Probe, { ready }))) }
  await connect(true)
  return { view: () => current, focus, connect }
}

test('a failed startup can retry and restore the saved workspace', async t => {
  const settings = t.mock.fn(async () => saved('a'))
  settings.mock.mockImplementationOnce(() => Promise.reject('storage'))
  const { view, focus } = await mount(t, { settings })
  assert.equal(view().error, 'storage')
  assert.equal(view().chat, undefined)
  assert.equal(focus.mock.callCount(), 0)
  await act(() => view().reload())
  assert.equal(view().error, undefined)
  assert.equal(view().workspace?.id, 'a')
  assert.equal(focus.mock.callCount(), 1)
})

test('restore follows the saved selection and cancellation keeps the active draft', async t => {
  const selectWorkspace = t.mock.fn(async (id: string) => saved(id))
  const { view, focus } = await mount(t, { selectWorkspace })
  assert.equal(view().workspace?.id, 'a')
  assert.equal(view().chat?.workspaceId, 'a')
  await act(() => view().update({ draft: 'keep this' }))
  const first = view().chat!
  await act(() => view().pick())
  assert.equal(view().chat, first)
  assert.equal(focus.mock.callCount(), 1)
  await act(() => view().select({ kind: 'new', workspaceId: 'a' }))
  assert.equal(view().chat?.draft, '')
  assert.notEqual(view().chat?.id, first.id)
  assert.equal(selectWorkspace.mock.callCount(), 0)
  await act(() => view().select({ kind: 'workspace', workspaceId: 'b' }))
  await act(() => view().select({ kind: 'chat', chat: first }))
  assert.deepEqual(selectWorkspace.mock.calls.map(c => c.arguments[0]), ['b', 'a'])
  assert.equal(view().chat?.draft, 'keep this')
  assert.equal(view().chats.length, 3)
})

test('only a committed workspace change takes focus, even with overlapping actions', async t => {
  const pending = Promise.withResolvers<Settings>()
  const selectWorkspace = t.mock.fn(() => pending.promise)
  const pickWorkspace = t.mock.fn(async () => null)
  const { view, focus } = await mount(t, { selectWorkspace, pickWorkspace })
  await act(() => {
    void view().select({ kind: 'new', workspaceId: 'b' })
    void view().select({ kind: 'new', workspaceId: 'a' })
    void view().pick()
  })
  assert.equal(view().switching, true)
  assert.equal(view().workspace?.id, 'a')
  assert.equal(view().chats.length, 1)
  assert.equal(selectWorkspace.mock.callCount(), 1)
  assert.equal(pickWorkspace.mock.callCount(), 0)
  assert.equal(focus.mock.callCount(), 1)
  await act(async () => pending.resolve(saved('b')))
  assert.equal(view().switching, false)
  assert.equal(view().workspace?.id, 'b')
  assert.equal(view().chats.length, 2)
  assert.equal(focus.mock.callCount(), 2)
})

test('a rejected selection keeps the original chat and allows another pick', async t => {
  const { view, focus } = await mount(t, {
    selectWorkspace: () => Promise.reject('missingWorkspace'),
    pickWorkspace: async () => saved('b'),
  })
  const first = view().chat
  await act(() => view().select({ kind: 'workspace', workspaceId: 'b' }))
  assert.equal(view().error, 'missingWorkspace')
  assert.equal(view().switching, false)
  assert.equal(view().chat, first)
  assert.equal(focus.mock.callCount(), 1)
  await act(() => view().pick())
  assert.equal(view().error, undefined)
  assert.equal(view().workspace?.id, 'b')
})

test('a mismatched workspace response cannot take focus or replace a draft', async t => {
  const { view, focus } = await mount(t, { selectWorkspace: async () => saved('a') })
  await act(() => view().update({ draft: 'keep this' }))
  const original = view().chat
  await act(() => view().select({ kind: 'new', workspaceId: 'b' }))
  assert.equal(view().error, 'missingWorkspace')
  assert.equal(view().chat, original)
  assert.equal(view().chats.length, 1)
  assert.equal(focus.mock.callCount(), 1)
})

const alpha = { id: 'alpha', name: 'A', baseUrl: 'https://a.example/v1', models: ['shared', 'second'] }
const beta = { ...alpha, id: 'beta', name: 'B', baseUrl: 'https://b.example/v1' }
const configured = async () => ({ ...saved('a'), providers: [alpha, beta] })
type Send = WorkspaceDesktop['send']

test('a stopped draft survives reopening, loading a prior turn and saving the index again', async t => {
  const [first] = index.chats
  const workspace = { id: first.workspaceId, path: '/A' }
  const provider = { ...alpha, id: first.providerId! }
  let stored: ChatIndex | undefined
  const { view } = await mount(t, {
    settings: async () => ({ selected: workspace.id, workspaces: [workspace], providers: [provider] }),
    loadChats: async () => structuredClone(index) as ChatIndex,
    history: async () => ({
      turns: [{ turnId: 'earlier', outcome: 'completed', items: [], text: 'only in Codex' }], nextCursor: null,
    }),
    saveChats: async value => { stored = value },
  })
  assert.equal(view().chat?.exchanges[0].text, 'only in Codex')
  assert.equal(view().chat?.draft, first.draft)
  assert.equal(status(view().chat!), 'stopped')
  assert.ok(view().retry)
  await act(async () => { await view().storage.save() })
  assert.deepEqual(JSON.parse(JSON.stringify(stored)), index)
})

test('a whitespace-only draft can switch providers in place', async t => {
  const { view } = await mount(t, { settings: configured })
  const original = view().chat!.id
  await act(() => view().update({ draft: ' \t\n　' }))
  await act(async () => view().chooseProvider(beta.id))
  assert.equal(view().chat?.id, original)
  assert.equal(view().chat?.providerId, beta.id)
  assert.equal(view().send, undefined)
  assert.equal(view().chats.length, 1)
})

test('a history outage keeps the saved outcome and blocks sends until reloaded', async t => {
  const history = t.mock.fn(async () => ({
    turns: [{ turnId: 'first', text: 'previous message', items: [], outcome: 'completed' as const }],
    nextCursor: null,
  }))
  history.mock.mockImplementationOnce(() => Promise.reject('threadUnavailable'))
  const { view } = await mount(t, {
    settings: configured, history,
    loadChats: async () => ({ active: 4, chats: [{
      id: 4, workspaceId: 'a', threadId: 'thread', providerId: alpha.id, model: 'shared',
      outcome: 'completed', title: 'Chat', draft: 'continue',
    }] }),
  })
  assert.equal(status(view().chat!), 'historyUnavailable')
  assert.equal(view().chat?.outcome, 'completed')
  assert.equal(view().send, undefined)
  assert.equal(view().retry, undefined)
  await act(async () => view().history.reloadHistory())
  assert.equal(status(view().chat!), 'completed')
  assert.equal(view().chat?.draft, 'continue')
  assert.ok(view().send)
  assert.equal(view().retry, undefined)
})

test('stopping before acknowledgement restores a retryable draft until it is edited', async t => {
  const sends: Parameters<Send>[] = []
  const { view } = await mount(t, {
    settings: configured,
    send: async (input, report) => { sends.push([input, report]) },
    stop: async attempt => {
      const [input, report] = sends.at(-1)!
      assert.equal(attempt, input.attempt)
      report({ type: 'stopped' })
    },
  })
  await act(() => view().update({ draft: 'original input' }))
  await act(async () => view().send!())
  await act(() => view().stop())
  assert.equal(sends.length, 1)
  assert.equal(view().chat?.draft, 'original input')
  assert.deepEqual(view().chat?.exchanges, [])
  assert.equal(typeof view().retry, 'function')
  await act(async () => view().retry!())
  assert.equal(sends[1][0].text, 'original input')
  assert.notEqual(sends[1][0].attempt, sends[0][0].attempt)
  await act(() => view().stop())
  await act(() => view().update({ draft: 'new input' }))
  assert.equal(view().retry, undefined)
  assert.ok(view().send)
})

test('a provider change keeps an unsent draft private and reuses a truly blank chat', async t => {
  const { view } = await mount(t, { settings: configured })
  const original = view().chat!.id
  await act(() => view().chooseProvider(beta.id))
  assert.equal(view().chat?.id, original)
  await act(() => view().update({ draft: 'private to B' }))
  await act(async () => view().chooseProvider(alpha.id))
  assert.notEqual(view().chat?.id, original)
  assert.equal(view().chat?.draft, '')
  const saved = view().chats.find(c => c.id === original)!
  assert.equal(saved.providerId, beta.id)
  assert.equal(saved.draft, 'private to B')
})

test('thread discovery follows cursors and late history cannot replace a newer selection', async t => {
  const first = Promise.withResolvers<HistoryPage>()
  const a = { threadId: 'A', providerId: alpha.id, model: 'shared', preview: 'First', cwd: '/A' }
  const b = { ...a, threadId: 'B', providerId: beta.id, preview: 'Other' }
  const listThreads = t.mock.fn(async (cursor?: string) => cursor
    ? { threads: [b, b, { ...b, cwd: '/unknown', threadId: 'unrelated' }], nextCursor: null }
    : { threads: [a], nextCursor: 'page-2' })
  const page = (text: string) => ({
    turns: [{ turnId: text, outcome: 'completed' as const, items: [], text }], nextCursor: null,
  })
  const { view } = await mount(t, {
    settings: configured, listThreads,
    loadChats: async () => ({ active: 5, chats: [
      { id: 5, workspaceId: 'a', threadId: 'A', providerId: alpha.id, model: 'second', title: 'First', draft: 'mine' },
    ] }),
    history: async id => id === 'A' ? first.promise : page('B only'),
  })
  assert.deepEqual(listThreads.mock.calls.map(c => c.arguments[0]), [undefined, 'page-2'])
  assert.deepEqual(view().chats.map(c => c.threadId), ['A', 'B'])
  assert.equal(view().chat?.model, 'second')
  const other = view().chats[1]
  await act(() => view().select({ kind: 'chat', chat: other }))
  await act(async () => first.resolve(page('A only')))
  assert.equal(view().chat?.providerId, beta.id)
  assert.equal(view().chat?.exchanges[0].text, 'B only')
  assert.equal(view().chats[0].sync.kind, 'history')
  await act(() => view().select({ kind: 'chat', chat: view().chats[0] }))
  assert.equal(view().chat?.exchanges[0].text, 'A only')
  assert.equal(view().chat?.draft, 'mine')
})

test('changing provider isolates running chats, stop targets one attempt and changing model keeps the thread', async t => {
  const sends: Parameters<Send>[] = []
  const stop = t.mock.fn(async (_id: number) => {})
  const { view } = await mount(t, {
    settings: configured, stop,
    send: async (input, report) => { sends.push([input, report]) },
  })
  await act(() => view().update({ draft: 'only-A' }))
  await act(async () => { view().send!(); view().send!() })
  assert.equal(sends.length, 1)
  const [first, reportA] = sends[0]
  await act(() => {
    reportA({ type: 'started', threadId: 'thread-A' })
    reportA({ type: 'turn', turnId: 'A1' })
    reportA({ type: 'waiting', waiting: true })
  })
  const a = view().chat!
  assert.equal(status(a), 'approval')
  await act(async () => view().chooseProvider(beta.id))
  const b = view().chat!
  assert.equal(b.workspaceId, a.workspaceId)
  assert.equal(b.providerId, beta.id)
  assert.equal(b.draft, '')
  assert.deepEqual(b.exchanges, [])
  await act(() => view().update({ draft: 'only-B' }))
  await act(async () => view().send!())
  const [second, reportB] = sends[1]
  assert.equal(second.threadId, undefined)
  assert.equal(second.text, 'only-B')
  await act(() => view().select({ kind: 'chat', chat: a }))
  await act(() => view().stop())
  assert.deepEqual(stop.mock.calls.map(c => c.arguments[0]), [first.attempt])
  assert.equal(status(view().chat!), 'stopping')
  await act(() => {
    reportA({ type: 'stopped' })
    reportB({ type: 'started', threadId: 'thread-B' })
    reportB({ type: 'message', itemId: 'same', text: 'B reply' })
    reportB({ type: 'completed' })
    reportA({ type: 'delta', itemId: 'same', delta: 'late' })
  })
  assert.equal(status(view().chat!), 'stopped')
  assert.equal(view().chats.find(c => c.id === b.id)?.exchanges[0].items[0].text, 'B reply')
  await act(() => view().update({ draft: 'continue', model: 'second' }))
  await act(async () => view().send!())
  assert.equal(sends[2][0].threadId, 'thread-A')
  assert.equal(sends[2][0].model, 'second')
  assert.equal(view().chats.length, 2)
})

test('reconnection checks history before retry and ignores the previous channel', async t => {
  const page = Promise.withResolvers<HistoryPage>()
  const sends: Parameters<Send>[] = []
  const { view, connect } = await mount(t, {
    settings: configured, history: () => page.promise,
    send: async (input, report) => { sends.push([input, report]) },
  })
  await act(() => view().update({ draft: 'question' }))
  await act(async () => view().send!())
  const report = sends[0][1]
  await act(() => {
    report({ type: 'started', threadId: 'thread' })
    report({ type: 'turn', turnId: 'turn' })
    report({ type: 'delta', itemId: 'item', delta: 'partial' })
  })
  await connect(false)
  await connect(true)
  assert.equal(view().retry, undefined)
  assert.equal(view().send, undefined)
  assert.equal(view().chat?.exchanges[0].items[0].text, 'partial')
  await act(async () => page.resolve({
    turns: [{ turnId: 'turn', text: 'question', outcome: 'stopped' as const, items: [] }], nextCursor: null,
  }))
  assert.equal(sends.length, 1)
  await act(async () => view().retry!())
  assert.equal(sends.length, 2)
  assert.equal(sends[1][0].threadId, 'thread')
  assert.equal(sends[1][0].text, 'question')
  await act(() => report({ type: 'completed' }))
  assert.equal(status(view().chat!), 'generating')
})

test('a retired provider remains readable and another provider opens an empty sibling', async t => {
  const { view } = await mount(t, {
    settings: configured,
    loadChats: async () => ({ active: 19, chats: [
      { id: 18, workspaceId: 'a', draft: '', title: '' },
      { id: 19, workspaceId: 'a', providerId: 'retired', model: 'shared', draft: 'private', threadId: 't', title: 'old' },
    ] }),
    history: async () => ({
      turns: [{ turnId: 'old', text: 'private history', items: [], outcome: 'completed' as const }], nextCursor: null,
    }),
  })
  assert.equal(view().chat?.id, 19)
  assert.equal(view().chat?.exchanges[0].text, 'private history')
  assert.equal(view().send, undefined)
  await act(async () => view().chooseProvider(beta.id))
  assert.equal(view().chat?.draft, '')
  assert.equal(view().chat?.threadId, undefined)
  assert.equal(view().chat?.providerId, beta.id)
  assert.equal(view().chats.find(c => c.id === 19)?.draft, 'private')
})
