import assert from 'node:assert/strict'
import test, { type TestContext } from 'node:test'
import { Window } from 'happy-dom'
import { act, createElement } from 'react'
import { createRoot } from 'react-dom/client'
import { status } from '../src/chats.ts'
import type { ChatIndex } from '../src/chatIndex.ts'
import index from './chat-index.json' with { type: 'json' }
import type { HistoryPage, Settings, TurnSummary } from '../src/desktop.ts'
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
    latestTurn: async () => null,
    beforeClose: async () => () => {},
    stop: async () => {},
    imageSupport: async () => ({}),
    nativeImages: async () => [],
    storeImage: async () => assert.fail('unexpected image'),
    decide: async () => assert.fail('unexpected approval'),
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
  assert.equal(view().navigation.error, 'storage')
  assert.equal(view().chat, undefined)
  assert.equal(focus.mock.callCount(), 0)
  await act(() => view().navigation.reload())
  assert.equal(view().navigation.error, undefined)
  assert.equal(view().workspace?.id, 'a')
  assert.equal(focus.mock.callCount(), 1)
})

test('restore follows the saved selection and cancellation keeps the active draft', async t => {
  const selectWorkspace = t.mock.fn(async (id: string) => saved(id))
  const { view, focus } = await mount(t, { selectWorkspace })
  assert.equal(view().workspace?.id, 'a')
  assert.equal(view().chat?.workspaceId, 'a')
  await act(() => view().composer.update({ draft: 'keep this' }))
  const first = view().chat!
  await act(() => view().navigation.pick())
  assert.equal(view().chat, first)
  assert.equal(focus.mock.callCount(), 1)
  await act(() => view().navigation.select({ kind: 'new', workspaceId: 'a' }))
  assert.equal(view().chat?.draft, '')
  assert.notEqual(view().chat?.id, first.id)
  assert.equal(selectWorkspace.mock.callCount(), 0)
  await act(() => view().navigation.select({ kind: 'workspace', workspaceId: 'b' }))
  await act(() => view().navigation.select({ kind: 'chat', chat: first }))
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
    void view().navigation.select({ kind: 'new', workspaceId: 'b' })
    void view().navigation.select({ kind: 'new', workspaceId: 'a' })
    void view().navigation.pick()
  })
  assert.equal(view().navigation.switching, true)
  assert.equal(view().workspace?.id, 'a')
  assert.equal(view().chats.length, 1)
  assert.equal(selectWorkspace.mock.callCount(), 1)
  assert.equal(pickWorkspace.mock.callCount(), 0)
  assert.equal(focus.mock.callCount(), 1)
  await act(async () => pending.resolve(saved('b')))
  assert.equal(view().navigation.switching, false)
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
  await act(() => view().navigation.select({ kind: 'workspace', workspaceId: 'b' }))
  assert.equal(view().navigation.error, 'missingWorkspace')
  assert.equal(view().navigation.switching, false)
  assert.equal(view().chat, first)
  assert.equal(focus.mock.callCount(), 1)
  await act(() => view().navigation.pick())
  assert.equal(view().navigation.error, undefined)
  assert.equal(view().workspace?.id, 'b')
})

test('a mismatched workspace response cannot take focus or replace a draft', async t => {
  const { view, focus } = await mount(t, { selectWorkspace: async () => saved('a') })
  await act(() => view().composer.update({ draft: 'keep this' }))
  const original = view().chat
  await act(() => view().navigation.select({ kind: 'new', workspaceId: 'b' }))
  assert.equal(view().navigation.error, 'missingWorkspace')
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
  assert.ok(view().composer.retry)
  await act(async () => { await view().storage.save() })
  assert.deepEqual(JSON.parse(JSON.stringify(stored)), index)
})

test('a whitespace-only draft can switch providers in place', async t => {
  const { view } = await mount(t, { settings: configured })
  const original = view().chat!.id
  await act(() => view().composer.update({ draft: ' \t\n　' }))
  await act(async () => view().composer.chooseProvider(beta.id))
  assert.equal(view().chat?.id, original)
  assert.equal(view().chat?.providerId, beta.id)
  assert.equal(view().composer.send, undefined)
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
  assert.equal(view().composer.send, undefined)
  assert.equal(view().composer.retry, undefined)
  await act(async () => view().history.reloadHistory())
  assert.equal(status(view().chat!), 'completed')
  assert.equal(view().chat?.draft, 'continue')
  assert.ok(view().composer.send)
  assert.equal(view().composer.retry, undefined)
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
  await act(() => view().composer.update({ draft: 'original input' }))
  await act(async () => view().composer.send!())
  await act(() => view().composer.stop())
  assert.equal(sends.length, 1)
  assert.equal(view().chat?.draft, 'original input')
  assert.deepEqual(view().chat?.exchanges, [])
  assert.equal(typeof view().composer.retry, 'function')
  await act(async () => view().composer.retry!())
  assert.equal(sends[1][0].text, 'original input')
  assert.notEqual(sends[1][0].attempt, sends[0][0].attempt)
  await act(() => view().composer.stop())
  await act(() => view().composer.update({ draft: 'new input' }))
  assert.equal(view().composer.retry, undefined)
  assert.ok(view().composer.send)
})

test('a provider change keeps an unsent draft private and reuses a truly blank chat', async t => {
  const { view } = await mount(t, { settings: configured })
  const original = view().chat!.id
  await act(() => view().composer.chooseProvider(beta.id))
  assert.equal(view().chat?.id, original)
  await act(() => view().composer.update({ draft: 'private to B' }))
  await act(async () => view().composer.chooseProvider(alpha.id))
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
  await act(() => view().navigation.select({ kind: 'chat', chat: other }))
  await act(async () => first.resolve(page('A only')))
  assert.equal(view().chat?.providerId, beta.id)
  assert.equal(view().chat?.exchanges[0].text, 'B only')
  assert.equal(view().chats[0].sync.kind, 'history')
  await act(() => view().navigation.select({ kind: 'chat', chat: view().chats[0] }))
  assert.equal(view().chat?.exchanges[0].text, 'A only')
  assert.equal(view().chat?.draft, 'mine')
})

test('discovery fills missing labels without opening chats or replacing a saved outcome', async t => {
  const thread = { providerId: alpha.id, model: 'shared', cwd: '/A', preview: 'First' }
  const latestTurn = t.mock.fn(async (id: string): Promise<TurnSummary> =>
    ({ turnId: id, outcome: id === 'done' ? 'completed' : 'failed' }))
  const history = t.mock.fn(async () => ({ turns: [], nextCursor: null }))
  const { view } = await mount(t, {
    settings: configured, latestTurn, history,
    loadChats: async () => ({ active: 1, chats: [
      { id: 1, workspaceId: 'a', title: '', draft: '' },
      { id: 2, workspaceId: 'a', title: 'Saved', draft: '', threadId: 'saved', outcome: 'stopped' },
    ] }),
    listThreads: async () => ({ nextCursor: null, threads: [
      { ...thread, threadId: 'saved' }, { ...thread, threadId: 'done' },
      { ...thread, threadId: 'error' }, { ...thread, threadId: 'error' },
      { ...thread, threadId: 'live', activity: 'generating' },
      { ...thread, threadId: 'waiting', activity: 'approval' },
    ] }),
  })
  assert.deepEqual(view().chats.map(status), [undefined, 'stopped', 'completed', 'failed', 'generating', 'approval'])
  assert.deepEqual(latestTurn.mock.calls.map(c => c.arguments[0]), ['done', 'error'])
  assert.equal(history.mock.callCount(), 0)
})

test('a late sidebar lookup cannot override a conversation opened while it was pending', async t => {
  const lookup = Promise.withResolvers<TurnSummary>()
  const { view } = await mount(t, {
    settings: configured, latestTurn: () => lookup.promise,
    listThreads: async () => ({ nextCursor: null, threads: [
      { threadId: 'one', providerId: alpha.id, model: 'shared', cwd: '/A', preview: 'First' },
    ] }),
    history: async () => ({
      turns: [{ turnId: 'first', outcome: 'completed', text: 'First', items: [] }], nextCursor: null,
    }),
  })
  await act(() => view().navigation.select({ kind: 'chat', chat: view().chats[1] }))
  await act(async () => lookup.resolve({ turnId: 'first', outcome: 'failed' }))
  assert.equal(status(view().chat!), 'completed')
})

test('the sidebar follows discovered activity through approval to completion without opening a chat', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const latestTurn = t.mock.fn(async (): Promise<TurnSummary> => ({ turnId: 'one', outcome: 'completed' }))
  latestTurn.mock.mockImplementationOnce(async () => ({ turnId: 'one', activity: 'approval', outcome: null }))
  const history = t.mock.fn(async () => ({ turns: [], nextCursor: null }))
  const { view } = await mount(t, {
    settings: configured, latestTurn, history,
    listThreads: async () => ({ nextCursor: null, threads: [
      { threadId: 'A', providerId: alpha.id, model: 'shared', cwd: '/A', preview: 'First', activity: 'generating' },
    ] }),
  })
  const label = () => status(view().chats[1])
  assert.equal(label(), 'generating')
  await act(async () => t.mock.timers.tick(5000))
  assert.equal(label(), 'approval')
  await act(async () => t.mock.timers.tick(5000))
  assert.equal(label(), 'completed')
  await act(async () => t.mock.timers.tick(30000))
  assert.equal(latestTurn.mock.callCount(), 2)
  assert.equal(history.mock.callCount(), 0)
})

test('a failed sidebar read retries independently of an unknown result and other rows', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const latestTurn = t.mock.fn(async (id: string): Promise<TurnSummary> =>
    ({ turnId: id, outcome: id === 'unknown' ? null : 'completed' }))
  latestTurn.mock.mockImplementationOnce(async () => { throw 'timeout' })
  const { view } = await mount(t, {
    settings: configured, latestTurn,
    listThreads: async () => ({ nextCursor: null, threads: ['retry', 'unknown', 'ready'].map(threadId =>
      ({ threadId, providerId: alpha.id, model: 'shared', cwd: '/A', preview: threadId })) }),
  })
  assert.deepEqual(view().chats.map(status), [undefined, 'historyUnavailable', 'unconfirmed', 'completed'])
  await act(async () => t.mock.timers.tick(5000))
  assert.deepEqual(view().chats.map(status), [undefined, 'completed', 'unconfirmed', 'completed'])
  await act(async () => t.mock.timers.tick(30000))
  assert.deepEqual(latestTurn.mock.calls.map(c => c.arguments[0]), ['retry', 'unknown', 'ready', 'retry'])
})

test('restored sidebar rows follow the current turn and keep pending drafts tied to the original input', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const thread = { providerId: alpha.id, model: 'shared', cwd: '/A', preview: 'First' }
  const row = { workspaceId: 'a', title: 'First', draft: '', providerId: alpha.id, model: 'shared' }
  const latestTurn = t.mock.fn(async (threadId: string): Promise<TurnSummary> => {
    if (threadId === 'resume') return { turnId: 'one', outcome: 'stopped' }
    if (threadId === 'draft') return { turnId: 'previous', outcome: 'completed' }
    return { turnId: 'two', outcome: 'failed' }
  })
  const { view } = await mount(t, {
    settings: configured, latestTurn,
    loadChats: async () => ({ active: 1, chats: [
      { ...row, id: 1 },
      { ...row, id: 2, threadId: 'resume', recovery: { turnId: 'one', text: 'hello', items: [] } },
      { ...row, id: 3, threadId: 'draft', draftRestored: true, draft: 'retry', outcome: 'failed',
        recovery: { previousId: 'previous', text: 'retry', items: [] } },
      { ...row, id: 4, threadId: 'live', outcome: 'completed' },
    ] }),
    listThreads: async () => ({ nextCursor: null, threads: [
      { ...thread, threadId: 'live', activity: 'approval' },
    ] }),
  })
  assert.deepEqual(view().chats.map(status), [undefined, 'stopped', 'failed', 'approval'])
  assert.equal(view().chats[1].recovery?.text, 'hello')
  assert.equal(view().chats[2].draft, 'retry')
  assert.equal(view().chats[2].draftRestored, true)
  await act(async () => t.mock.timers.tick(5000))
  assert.equal(status(view().chats[3]), 'failed')
  assert.equal(latestTurn.mock.callCount(), 3)
})

test('a reconnect replaces background reads and ignores the old connection', async t => {
  const old = Promise.withResolvers<TurnSummary>()
  const latestTurn = t.mock.fn(async (): Promise<TurnSummary> => ({ turnId: 'one', outcome: 'completed' }))
  latestTurn.mock.mockImplementationOnce(() => old.promise)
  const { view, connect } = await mount(t, {
    settings: configured, latestTurn,
    listThreads: async () => ({ nextCursor: null, threads: [
      { providerId: alpha.id, model: 'shared', cwd: '/A', preview: 'First', threadId: 'A' },
    ] }),
  })
  await connect(false)
  await connect(true)
  assert.equal(status(view().chats[1]), 'completed')
  await act(async () => old.resolve({ turnId: 'one', outcome: 'failed' }))
  assert.equal(status(view().chats[1]), 'completed')
  assert.equal(latestTurn.mock.callCount(), 2)
})

test('persistent summary failures back off and disconnect cancels the next retry', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const latestTurn = t.mock.fn(async () => { throw 'timeout' })
  const { view, connect } = await mount(t, {
    settings: configured, latestTurn,
    listThreads: async () => ({ nextCursor: null, threads: [
      { providerId: alpha.id, model: 'shared', cwd: '/A', preview: 'First', threadId: 'A' },
    ] }),
  })
  let calls = 1
  for (const delay of [5000, 10000, 20000, 40000, 60000, 60000]) {
    await act(async () => t.mock.timers.tick(delay - 1))
    assert.equal(latestTurn.mock.callCount(), calls)
    await act(async () => t.mock.timers.tick(1))
    assert.equal(latestTurn.mock.callCount(), ++calls)
    assert.equal(status(view().chats[1]), 'historyUnavailable')
  }
  await connect(false)
  await act(async () => t.mock.timers.tick(120000))
  assert.equal(latestTurn.mock.callCount(), calls)
})

test('a missing stop notification resolves in the background without resending or consuming recovery', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  const sends: Parameters<Send>[] = []
  const latestTurn = t.mock.fn(async (): Promise<TurnSummary> => ({ turnId: 'one', outcome: 'stopped' }))
  latestTurn.mock.mockImplementationOnce(async () => ({ turnId: 'one', outcome: null, activity: 'generating' }))
  const history = t.mock.fn(async (): Promise<HistoryPage> => ({
    turns: [{ turnId: 'one', text: 'hello', items: [], outcome: 'stopped' }], nextCursor: null,
  }))
  const { view } = await mount(t, {
    settings: configured, latestTurn, history,
    send: async (input, report) => { sends.push([input, report]) },
  })
  await act(() => view().composer.update({ draft: 'hello' }))
  await act(async () => view().composer.send!())
  const report = sends[0][1]
  await act(() => {
    report({ type: 'started', threadId: 'thread' })
    report({ type: 'turn', turnId: 'one' })
    report({ type: 'delta', itemId: 'item', delta: 'partial' })
  })
  await act(() => view().composer.stop())
  await act(() => view().navigation.select({ kind: 'new', workspaceId: 'a' }))
  await act(() => view().composer.update({ draft: 'other draft' }))
  await act(async () => report({ type: 'checkHistory' }))
  assert.equal(status(view().chats[1]), 'generating')
  await act(async () => t.mock.timers.tick(5000))
  const first = view().chats[1]
  assert.equal(status(first), 'stopped')
  assert.equal(first.recovery?.items[0].text, 'partial')
  assert.equal(view().chat?.draft, 'other draft')
  assert.equal(history.mock.callCount(), 0)
  await act(() => view().navigation.select({ kind: 'chat', chat: first }))
  assert.equal(view().chat?.exchanges[0].items[0].text, 'partial')
  assert.ok(view().composer.retry)
  assert.equal(sends.length, 1)
})

test('a stop missing its completion checks history and preserves output until a confirmed result', async t => {
  const sends: Parameters<Send>[] = []
  const history = t.mock.fn(async (): Promise<HistoryPage> => ({
    turns: [{ turnId: 'one', text: 'hello', items: [], outcome: 'stopped' }], nextCursor: null,
  }))
  history.mock.mockImplementationOnce(async () => ({
    turns: [{ turnId: 'one', text: 'hello', items: [], outcome: null, activity: 'generating' }], nextCursor: null,
  }))
  const { view } = await mount(t, {
    settings: configured, history,
    send: async (input, report) => { sends.push([input, report]) },
  })
  await act(() => view().composer.update({ draft: 'hello' }))
  await act(async () => view().composer.send!())
  const report = sends[0][1]
  await act(() => {
    report({ type: 'started', threadId: 'thread' })
    report({ type: 'turn', turnId: 'one' })
    report({ type: 'delta', itemId: 'item', delta: 'partial' })
  })
  await act(() => view().composer.stop())
  await act(async () => report({ type: 'checkHistory' }))
  assert.equal(status(view().chat!), 'generating')
  assert.equal(view().chat?.exchanges.at(-1)?.items[0].text, 'partial')
  assert.equal(view().composer.retry, undefined)
  await act(() => view().composer.update({ draft: 'typing' }))
  assert.equal(view().chat?.draft, 'typing')
  assert.equal(view().composer.send, undefined)
  await act(async () => view().history.reloadHistory())
  assert.equal(status(view().chat!), 'stopped')
  assert.equal(view().chat?.exchanges.at(-1)?.items[0].text, 'partial')
  assert.equal(view().chat?.draft, 'typing')
  assert.ok(view().composer.send)
  assert.equal(sends.length, 1)
  await act(() => view().composer.update({ draft: '' }))
  await act(async () => view().composer.retry!())
  assert.equal(sends[1][0].text, 'hello')
  assert.equal(sends[1][0].threadId, 'thread')
})

test('changing provider isolates running chats, stop targets one attempt and changing model keeps the thread', async t => {
  const sends: Parameters<Send>[] = []
  const stop = t.mock.fn(async (_id: number) => {})
  const { view } = await mount(t, {
    settings: configured, stop,
    send: async (input, report) => { sends.push([input, report]) },
  })
  await act(() => view().composer.update({ draft: 'only-A' }))
  await act(async () => { view().composer.send!(); view().composer.send!() })
  assert.equal(sends.length, 1)
  const [first, reportA] = sends[0]
  await act(() => {
    reportA({ type: 'started', threadId: 'thread-A' })
    reportA({ type: 'turn', turnId: 'A1' })
    reportA({ type: 'waiting', waiting: true })
  })
  const a = view().chat!
  assert.equal(status(a), 'approval')
  await act(async () => view().composer.chooseProvider(beta.id))
  const b = view().chat!
  assert.equal(b.workspaceId, a.workspaceId)
  assert.equal(b.providerId, beta.id)
  assert.equal(b.draft, '')
  assert.deepEqual(b.exchanges, [])
  await act(() => view().composer.update({ draft: 'only-B' }))
  await act(async () => view().composer.send!())
  const [second, reportB] = sends[1]
  assert.equal(second.threadId, undefined)
  assert.equal(second.text, 'only-B')
  await act(() => view().navigation.select({ kind: 'chat', chat: a }))
  await act(() => view().composer.stop())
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
  await act(() => view().composer.update({ draft: 'continue', model: 'second' }))
  await act(async () => view().composer.send!())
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
  await act(() => view().composer.update({ draft: 'question' }))
  await act(async () => view().composer.send!())
  const report = sends[0][1]
  await act(() => {
    report({ type: 'started', threadId: 'thread' })
    report({ type: 'turn', turnId: 'turn' })
    report({ type: 'delta', itemId: 'item', delta: 'partial' })
  })
  await connect(false)
  await connect(true)
  assert.equal(view().composer.retry, undefined)
  assert.equal(view().composer.send, undefined)
  assert.equal(view().chat?.exchanges[0].items[0].text, 'partial')
  await act(async () => page.resolve({
    turns: [{ turnId: 'turn', text: 'question', outcome: 'stopped' as const, items: [] }], nextCursor: null,
  }))
  assert.equal(sends.length, 1)
  await act(async () => view().composer.retry!())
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
  assert.equal(view().composer.send, undefined)
  await act(async () => view().composer.chooseProvider(beta.id))
  assert.equal(view().chat?.draft, '')
  assert.equal(view().chat?.threadId, undefined)
  assert.equal(view().chat?.providerId, beta.id)
  assert.equal(view().chats.find(c => c.id === 19)?.draft, 'private')
})

test('approval in A survives an image-only send in B and cannot transfer to another attempt', async t => {
  const sends: Parameters<Send>[] = []
  const decide = t.mock.fn(async (_attempt: number, _token: string, _allow: boolean) => {})
  let stored: ChatIndex | undefined
  const { view, connect } = await mount(t, {
    settings: configured, decide, nativeImages: async () => ['photo'],
    saveChats: async index => { stored = index },
    send: async (input, report) => { sends.push([input, report]) },
  })
  await act(() => view().composer.update({ draft: 'only-A' }))
  await act(async () => view().composer.send!())
  const [first, reportA] = sends[0]
  const prompt = { token: 'unique', kind: 'command' as const, details: 'printf example' }
  await act(() => {
    reportA({ type: 'started', threadId: 'thread-A' })
    reportA({ type: 'turn', turnId: 'first' })
    reportA({ type: 'approval', prompt })
    reportA({ type: 'approval', prompt })
    reportA({ type: 'waiting', waiting: false })
  })
  const a = view().chat!
  await act(() => view().composer.chooseProvider(beta.id))
  await act(async () => view().composer.attach('clipboard'))
  assert.deepEqual(view().chat?.images, ['photo'])
  await act(async () => view().composer.send!())
  assert.equal(sends.length, 2)
  assert.equal(sends[1][0].providerId, beta.id)
  assert.deepEqual(sends[1][0].images, ['photo'])
  assert.equal(sends[1][0].text, '')
  assert.equal(sends[1][0].threadId, undefined)
  assert.equal(status(view().chat!), 'generating')
  await act(() => view().navigation.select({ kind: 'chat', chat: a }))
  assert.equal(status(view().chat!), 'approval')
  const turn = view().chat!.sync
  assert.ok(turn.kind === 'turn')
  assert.deepEqual(turn.prompts, [prompt])
  await act(async () => { await view().storage.save() })
  assert.ok(!JSON.stringify(stored).includes(prompt.token))
  await view().composer.decide(turn.attempt, prompt.token, false)
  assert.deepEqual(decide.mock.calls[0].arguments, [first.attempt, prompt.token, false])
  await act(() => reportA({ type: 'resolved', token: prompt.token }))
  assert.equal(status(view().chat!), 'generating')
  await connect(false)
  await act(() => reportA({ type: 'approval', prompt }))
  assert.notEqual(status(view().chat!), 'approval')
})

test('a pending drop belongs to its original chat and a text-only model keeps the draft editable', async t => {
  const drop = Promise.withResolvers<string[]>()
  const { view } = await mount(t, {
    settings: configured, nativeImages: () => drop.promise,
    imageSupport: async () => ({ shared: false, second: true }),
  })
  await act(() => view().composer.update({ draft: 'image prompt' }))
  const a = view().chat!
  await act(() => view().composer.attach({ token: 'drop' }))
  assert.equal(view().composer.send, undefined)
  await act(() => view().navigation.select({ kind: 'new', workspaceId: 'a' }))
  await act(async () => drop.resolve(['file']))
  assert.equal(view().chat?.images, undefined)
  await act(() => view().navigation.select({ kind: 'chat', chat: a }))
  assert.equal(view().chat?.draft, 'image prompt')
  assert.deepEqual(view().chat?.images, ['file'])
  assert.equal(view().composer.support, false)
  assert.equal(view().composer.send, undefined)
  await act(() => view().composer.update({ model: 'second' }))
  assert.ok(view().composer.send)
  await act(() => view().composer.update({ model: 'shared', images: [] }))
  assert.ok(view().composer.send)
})

test('closing during image import flushes the completed attachment before allowing exit', async t => {
  const reading = Promise.withResolvers<string[]>()
  let flush!: () => Promise<boolean>
  let stored: ChatIndex | undefined
  const { view } = await mount(t, {
    settings: configured,
    nativeImages: () => reading.promise,
    beforeClose: async callback => { flush = callback; return () => {} },
    saveChats: async index => { stored = index },
  })
  await act(() => view().composer.attach('clipboard'))
  const closing = flush()
  await act(async () => {
    reading.resolve(['cached'])
    assert.ok(await closing)
    assert.deepEqual(stored?.chats[0].images, ['cached'])
  })
})
