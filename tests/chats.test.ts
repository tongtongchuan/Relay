import assert from 'node:assert/strict'
import test from 'node:test'
import { apply, blank, folderName, start, withProviders } from '../src/chats.ts'

const initial = { id: 'a', name: 'A', baseUrl: 'https://example.org/v1', models: ['same', 'other'] }
const replacement = { ...initial, id: 'b', baseUrl: 'https://example.net/v1' }
const draft = { ...blank(1, 'workspace', initial), draft: 'two\nlines' }
const started = apply(start(draft, 1), 1, { type: 'started', threadId: 'thread' })

test('only one attempt can own the last exchange and finish it', () => {
  const empty = blank(1, 'workspace')
  assert.equal(start(empty, 1), empty)
  assert.equal(start(started, 2), started)
  assert.equal(started.draft, '')
  assert.equal(started.threadId, 'thread')
  const partial = apply(started, 1, { type: 'delta', itemId: 'a', delta: 'O' })
  const answer = apply(partial, 1, { type: 'delta', itemId: 'a', delta: 'k' })
  assert.equal(answer.exchanges[0].items[0].text, 'Ok')
  const corrected = apply(answer, 1, { type: 'message', itemId: 'a', text: 'Okay' })
  const done = apply(corrected, 1, { type: 'completed' })
  assert.deepEqual(done.exchanges, [{ text: draft.draft, items: [{ id: 'a', text: 'Okay' }] }])
  assert.equal(done.pending, undefined)
  const next = start({ ...done, draft: 'second' }, 2)
  assert.equal(apply(next, 1, { type: 'failed', reason: 'offline' }), next)
})

test('an early failure restores the draft and an interrupted reply keeps the partial text', () => {
  const failed = apply(start(draft, 1), 1, { type: 'failed', reason: 'wrongTarget' })
  assert.equal(failed.draft, draft.draft)
  assert.equal(failed.error, 'wrongTarget')
  assert.equal(failed.exchanges.length, 0)
  const partial = apply(started, 1, { type: 'delta', itemId: 'a', delta: 'Hi' })
  const interrupted = apply(partial, 1, { type: 'failed', reason: 'offline' })
  assert.equal(interrupted.exchanges[0].items[0].text, 'Hi')
  assert.equal(interrupted.exchanges[0].error, 'offline')
  assert.equal(interrupted.pending, undefined)
})

test('provider edits never redirect an existing draft, pending request or thread', () => {
  const untouched = blank(1, 'folder')
  assert.equal(withProviders(untouched, [initial]).providerId, 'a')
  for (const chat of [draft, start(draft, 2), started, apply(started, 1, { type: 'completed' })]) {
    assert.equal(withProviders(chat, [replacement]), chat)
    assert.equal(withProviders(chat, []), chat)
  }
})

test('workspace labels retain root paths and handle both path separators', () => {
  for (const path of ['/tmp/中文 folder', 'C:\\Users\\中文 folder']) {
    assert.equal(folderName({ id: 'w', path }), '中文 folder')
  }
  assert.equal(folderName({ id: 'w', path: '/' }), '/')
})
