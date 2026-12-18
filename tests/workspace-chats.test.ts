import assert from 'node:assert/strict'
import test, { type TestContext } from 'node:test'
import { Window } from 'happy-dom'
import { act, createElement } from 'react'
import { createRoot } from 'react-dom/client'
import type { Settings } from '../src/desktop.ts'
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
    send: async () => assert.fail('unexpected send'),
    ...overrides,
  }
  let current: ReturnType<typeof useWorkspaceChats>
  function Probe() {
    current = useWorkspaceChats(true, focus, host)
    return null
  }
  t.after(async () => {
    await act(() => root.unmount())
    await window.happyDOM.close()
  })
  await act(async () => root.render(createElement(Probe)))
  return { view: () => current, focus }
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
