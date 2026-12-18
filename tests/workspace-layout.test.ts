import assert from 'node:assert/strict'
import test, { type TestContext } from 'node:test'
import { Window } from 'happy-dom'
import { act, createElement as h } from 'react'
import { createRoot } from 'react-dom/client'
import { useWorkspaceLayout } from '../src/useWorkspaceLayout.ts'
import { useShortcuts } from '../src/shortcuts.ts'

async function mount(t: TestContext) {
  const window = new Window({ width: 1000 })
  Object.assign(globalThis, {
    window, document: window.document, IS_REACT_ACT_ENVIRONMENT: true,
    HTMLElement: window.HTMLElement, HTMLSelectElement: window.HTMLSelectElement,
  })
  const root = createRoot(document.body.appendChild(document.createElement('div')))
  const stop = t.mock.fn()
  function Workspace() {
    const { drawer, sidebar, toggleSidebar } = useWorkspaceLayout()
    useShortcuts(false, {
      sidebar: toggleSidebar,
      escape: drawer ? toggleSidebar : stop,
      folder: undefined, newChat: undefined, settings: undefined, composer: undefined,
    })
    return h('div', null,
      sidebar && h('aside', null, h('header', null, h('button', { onClick: toggleSidebar }))),
      h('main', { inert: drawer },
        h('div', { className: 'composer' }, h('textarea'), h('button'), h('select'))))
  }
  await act(() => root.render(h(Workspace)))
  t.after(async () => {
    await act(() => root.unmount())
    await window.happyDOM.close()
  })
  return {
    resize: (width: number) => act(() => window.happyDOM.setInnerWidth(width)),
    sidebar: () => document.querySelector<HTMLButtonElement>('aside button'),
    field: document.querySelector('textarea')!,
    toggle: () => act(() => {
      window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'S', ctrlKey: true, shiftKey: true }))
    }),
    escape: () => act(() => {
      window.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape' }))
    }),
    stop,
  }
}

test('resizing a focused sidebar restores the composer without resetting the wide layout', async t => {
  const { sidebar, resize, field, toggle } = await mount(t)
  field.value = 'draft'
  field.setSelectionRange(2, 4)
  sidebar()!.focus()
  await resize(720)
  assert.equal(sidebar(), null)
  assert.equal(document.activeElement, field)
  await resize(721)
  assert.ok(sidebar())
  assert.equal(document.activeElement, field)
  await toggle()
  assert.equal(sidebar(), null)
  await resize(680)
  await resize(1000)
  assert.equal(sidebar(), null)
  assert.equal(document.activeElement, field)
  assert.equal(field.value, 'draft')
  assert.deepEqual([field.selectionStart, field.selectionEnd], [2, 4])
})

test('a drawer returns focus to its opener and Escape does not also stop a reply', async t => {
  const { toggle, sidebar, escape, stop, resize } = await mount(t)
  await resize(600)
  const opener = document.querySelector<HTMLButtonElement>('.composer button')!
  opener.focus()
  await toggle()
  assert.equal(document.activeElement, sidebar())
  await escape()
  assert.equal(sidebar(), null)
  assert.equal(document.activeElement, opener)
  assert.equal(stop.mock.callCount(), 0)
  await escape()
  assert.equal(stop.mock.callCount(), 1)
  await resize(1000)
  assert.ok(sidebar())
  assert.equal(document.activeElement, opener)
})
