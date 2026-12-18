import assert from 'node:assert/strict'
import test from 'node:test'
import { webAddress } from '../src/links.ts'
import { sendOnEnter, shortcut } from '../src/shortcuts.ts'
import { apply, blank, canSend, edit, opensNewChat, retryInput, start } from '../src/chats.ts'
import { restore, snapshot } from '../src/chatIndex.ts'
import { reconcile } from '../src/history.ts'
import { importImages } from '../src/imageInput.ts'
import limits from '../src/image-limits.json' with { type: 'json' }

const event = { key: 'Enter', keyCode: 13, shiftKey: false, isComposing: false,
  metaKey: false, ctrlKey: false, altKey: false, repeat: false }

test('Enter respects composition and new lines, and shortcuts use the native modifier', () => {
  assert.ok(sendOnEnter(event))
  for (const key of [{ shiftKey: true }, { isComposing: true }, { keyCode: 229 }]) {
    assert.ok(!sendOnEnter({ ...event, ...key }))
  }
  for (const mac of [true, false]) {
    const chord = { ...event, key: 'n', metaKey: mac, ctrlKey: !mac }
    assert.equal(shortcut(chord, mac), 'newChat')
    assert.equal(shortcut(chord, !mac), undefined)
    assert.equal(shortcut({ ...chord, isComposing: true }, mac), undefined)
    assert.equal(shortcut({ ...chord, key: 'S', shiftKey: true }, mac), 'sidebar')
  }
})

test('links must be absolute HTTP(S) destinations without credentials', () => {
  assert.equal(webAddress('HTTPS://EXAMPLE.org/path?q=1'), 'https://example.org/path?q=1')
  for (const unsafe of ['javascript:alert(1)', 'data:text/html,hi', '/private', 'file:///local',
    '//example.org', 'https://user:pass@example.org', 'https://bad name/', 'mailto:a@example.org']) {
    assert.equal(webAddress(unsafe), '')
  }
})

test('image imports count the current draft and reject oversized files before reading', async () => {
  const host = {
    storeImage: async () => assert.fail('unexpected image import'),
    nativeImages: async () => ['photo'],
  }
  const full = limits.maxImages
  const file = new File([new Uint8Array(limits.maxMiB * 1024 * 1024 + 1)], 'large.png', { type: 'image/png' })
  assert.deepEqual(await importImages([file], 0, host), { images: [], error: 'imageLimit' })
  assert.deepEqual(await importImages('clipboard', full - 1, host), { images: ['photo'] })
  assert.deepEqual(await importImages({ token: 'drop' }, full, host), { images: [], error: 'imageLimit' })
})

test('a failed image-only message is editable, survives restart and never matches a different photo', () => {
  const provider = { id: 'A', name: 'Test', baseUrl: 'https://example.org', models: ['custom'] }
  const draft = { ...blank(1, 'w', provider), images: ['photo'] }
  assert.ok(opensNewChat(draft))
  assert.ok(canSend(draft, [provider], true))
  assert.ok(!canSend(draft, [{ ...provider, textOnlyModels: ['custom'] }], true))
  const started = start(draft, 1)
  assert.deepEqual(restore(snapshot([started]).chats[0]).images, ['photo'])
  const failed = apply(started, 1, { type: 'failed', reason: 'missingImage' })
  assert.deepEqual(retryInput(failed)?.images, ['photo'])
  const disconnected = apply(apply(started, 1, { type: 'started', threadId: 'thread' }), 1,
    { type: 'failed', reason: 'offline' })
  const checked = reconcile(disconnected, { turns: [
    { text: '', items: [], images: ['other'], outcome: 'completed', turnId: 'other' },
  ], nextCursor: null })
  assert.deepEqual(checked.images, ['photo'])
  const confirmed = reconcile(disconnected, { turns: [
    { text: '', items: [], images: ['photo'], outcome: 'completed', turnId: 'actual' },
  ], nextCursor: null })
  assert.equal(confirmed.images, undefined)
  assert.deepEqual(confirmed.exchanges[0].images, ['photo'])
})

test('a confirmed image turn clears only its auto-restored draft after reconnecting', () => {
  const provider = { id: 'A', name: 'Test', baseUrl: 'https://example.org', models: ['custom'] }
  const draft = { ...blank(1, 'w', provider), draft: 'caption', images: ['photo'] }
  const started = apply(start(draft, 1), 1, { type: 'started', threadId: 'thread' })
  const acknowledged = apply(started, 1, { type: 'turn', turnId: 'ack' })
  const offline = apply(acknowledged, 1, { type: 'failed', reason: 'offline' })
  const turn = { turnId: 'ack', text: 'caption', images: ['photo'], items: [] }
  const pending = reconcile(offline, { turns: [{ ...turn, outcome: null, activity: 'generating' }], nextCursor: null })
  const page = { turns: [{ ...turn, outcome: 'completed' as const }], nextCursor: null }
  const done = reconcile(pending, page)
  assert.equal(done.draft, '')
  assert.equal(done.images, undefined)
  const edited = reconcile(edit(pending, { images: ['next'] }), page)
  assert.equal(edited.draft, 'caption')
  assert.deepEqual(edited.images, ['next'])
  const failed = reconcile(pending, { turns: [{ ...turn, outcome: 'failed' }], nextCursor: null })
  assert.deepEqual(retryInput(failed)?.images, ['photo'])
})
