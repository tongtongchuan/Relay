import assert from 'node:assert/strict'
import test from 'node:test'
import { apply, blank, canSend, edit, start, retryText } from '../src/chats.ts'
import { indexWriter, restore, snapshot, type ChatIndex } from '../src/chatIndex.ts'
import { prepend, reconcile } from '../src/history.ts'

const provider = { id: 'p', name: 'Provider', baseUrl: 'https://example.org/v1', models: ['model'] }
const initial = { ...blank(1, 'w', provider), draft: 'question' }
const sent = apply(start(initial, 1), 1, { type: 'started', threadId: 'thread' })
const acknowledged = apply(sent, 1, { type: 'turn', turnId: 'one' })
const partial = apply(acknowledged, 1, { type: 'delta', itemId: 'item', delta: 'partial' })
const completed = { turnId: 'one', text: 'question', items: [{ id: 'item', text: 'final reply' }], outcome: 'completed' as const }

test('a recovered attempt must check history before retrying, and a final answer supersedes local text', () => {
  const interrupted = restore(snapshot([partial], 1).chats[0])
  assert.equal(interrupted.exchanges[0].items[0].text, 'partial')
  assert.equal(retryText(interrupted), undefined)
  assert.equal(canSend({ ...interrupted, draft: 'wait' }, [provider], true), false)
  const recovered = reconcile(interrupted, { turns: [completed], nextCursor: null })
  assert.equal(recovered.exchanges.length, 1)
  assert.equal(recovered.exchanges[0].items[0].text, 'final reply')
  assert.equal(recovered.outcome, 'completed')
  assert.equal(retryText(recovered), undefined)
  assert.ok(!JSON.stringify(snapshot([recovered])).includes('final reply'))
})

test('an unknown turn is reconciled against a newer matching user input only', () => {
  const again = { ...sent, exchanges: [{ ...completed }, ...sent.exchanges] }
  const lost = apply(again, 1, { type: 'failed', reason: 'offline' })
  assert.equal(lost.draft, 'question')
  const unrecorded = reconcile(lost, { turns: [completed], nextCursor: null })
  assert.equal(retryText(unrecorded), 'question')
  assert.equal(unrecorded.exchanges.length, 1)
  const recorded = reconcile(lost, { turns: [completed, { ...completed, turnId: 'two' }], nextCursor: null })
  assert.equal(recorded.draft, '')
  assert.equal(recorded.exchanges.length, 2)
  assert.equal(retryText(recorded), undefined)
})

test('a history check preserves a manually retyped draft even if the lost turn was completed', () => {
  const lost = apply(sent, 1, { type: 'failed', reason: 'offline' })
  const edited = edit(edit(lost, { draft: '' }), { draft: initial.draft })
  const checked = reconcile(edited, { turns: [completed], nextCursor: null })
  assert.equal(checked.draft, initial.draft)
  assert.equal(checked.outcome, 'completed')
  assert.equal(retryText(checked), undefined)
})

test('interrupted items survive later turns and pagination without overwriting server messages', () => {
  const stopped = apply(partial, 1, { type: 'stopped' })
  assert.equal(retryText(stopped), 'question')
  const later = apply(start({ ...stopped, draft: 'another' }, 2), 2, { type: 'completed' })
  const restored = restore(snapshot([later], 1).chats[0])
  const newest = { ...completed, text: 'another', turnId: 'later' }
  const current = reconcile(restored, { turns: [newest], nextCursor: 'cursor' })
  const first = { ...completed, outcome: 'stopped' as const, items: [] }
  const both = prepend(current, { turns: [first, newest], nextCursor: null })
  assert.equal(both.exchanges.length, 2)
  assert.equal(both.exchanges[0].items[0].text, 'partial')
  assert.equal(both.exchanges[0].stopped, true)
  assert.equal(both.olderCursor, undefined)
  const corrected = prepend(current, { turns: [completed], nextCursor: null })
  assert.equal(corrected.exchanges[0].items[0].text, 'final reply')
})

test('reloading a stopped turn keeps a deliberately repeated draft', () => {
  const stopped = { ...apply(partial, 1, { type: 'stopped' }), draft: initial.draft }
  const current = restore(snapshot([stopped]).chats[0])
  const page = { turns: [{ ...completed, outcome: 'stopped' as const, items: [] }], nextCursor: null }
  const checked = reconcile(current, page)
  assert.equal(checked.draft, initial.draft)
  assert.equal(checked.exchanges[0].items[0].text, 'partial')
})

test('closing waits for the newest draft and a failed save can be retried', async () => {
  const first = Promise.withResolvers<void>()
  const writes: ChatIndex[] = []
  const failures: boolean[] = []
  const writer = indexWriter(async index => {
    writes.push(index)
    if (writes.length === 1) await first.promise
    if (writes.length === 2) throw new Error('disk full')
  }, failed => failures.push(failed))
  const original = snapshot([initial])
  const latest = snapshot([{ ...initial, draft: 'latest' }])
  writer.schedule(original)
  const saving = writer.flush()
  await Promise.resolve()
  writer.schedule(snapshot([sent]))
  writer.schedule(latest)
  const closing = writer.flush()
  assert.equal(saving, closing)
  assert.deepEqual(writes, [original])
  first.resolve()
  assert.equal(await closing, false)
  assert.equal(await writer.flush(), true)
  assert.deepEqual(writes, [original, latest, latest])
  assert.deepEqual(failures, [true, false])
})
