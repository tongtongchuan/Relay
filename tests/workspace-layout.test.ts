import assert from 'node:assert/strict'
import test, { type TestContext } from 'node:test'
import { Window } from 'happy-dom'
import { act, createElement as h } from 'react'
import { createRoot } from 'react-dom/client'
import { useWorkspaceLayout } from '../src/useWorkspaceLayout.ts'
import { useShortcuts } from '../src/shortcuts.ts'

function press(target: EventTarget, key: string, options: KeyboardEventInit = {}) {
  const event = new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...options })
  target.dispatchEvent(event)
  return event.defaultPrevented
}

async function mount(t: TestContext, mac = false) {
  const window = new Window({ width: 1000 })
  Object.assign(globalThis, {
    window, document: window.document, IS_REACT_ACT_ENVIRONMENT: true,
    HTMLElement: window.HTMLElement, HTMLSelectElement: window.HTMLSelectElement,
  })
  const root = createRoot(document.body.appendChild(document.createElement('div')))
  const stop = t.mock.fn()
  function Workspace() {
    const { drawer, sidebar, toggleSidebar } = useWorkspaceLayout()
    useShortcuts(mac, {
      sidebar: toggleSidebar,
      escape: drawer ? toggleSidebar : stop,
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
    toggle: () => act(() => { press(document, 'S', { ctrlKey: !mac, metaKey: mac, shiftKey: true }) }),
    escape: () => act(() => { press(document, 'Escape') }),
    stop,
  }
}

for (const mac of [false, true]) {
  test(`${mac ? 'Command' : 'Ctrl'}+N and O stay reserved before their actions are available`, async t => {
    const { field } = await mount(t, mac)
    const primary = { ctrlKey: !mac, metaKey: mac }
    for (const key of ['n', 'o']) {
      assert.equal(press(field, key, primary), true)
      assert.equal(press(field, key, { ...primary, isComposing: true }), false)
      assert.equal(press(field, key, { ctrlKey: mac, metaKey: !mac }), false)
    }
    assert.equal(press(field, 'c', primary), false)
  })
}

test('open dialogs keep their shortcuts and a native select keeps Escape', async t => {
  const { stop } = await mount(t)
  assert.equal(press(document.querySelector('select')!, 'Escape'), false)
  const dialog = document.body.appendChild(document.createElement('dialog'))
  dialog.showModal()
  assert.equal(press(dialog, 'n', { ctrlKey: true }), false)
  assert.equal(press(dialog, 'Escape'), false)
  assert.equal(stop.mock.callCount(), 0)
})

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
