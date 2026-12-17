import assert from 'node:assert/strict'
import test from 'node:test'
import { setImmediate } from 'node:timers/promises'
import { connect } from '../src/connection.ts'

const ready = { state: 'ready', platform: 'Linux', version: '1.2.3' }
const exited = { state: 'failed', reason: 'disconnected' }

test('a retry ignores late messages and command rejections from a disposed attempt', async () => {
  const statuses = []
  const update = status => statuses.push(status)
  const first = Promise.withResolvers()
  let oldChannel
  const dispose = connect(update, receive => {
    oldChannel = receive
    return first.promise
  })
  dispose()
  const close = connect(update, async receive => receive(ready))
  oldChannel(exited)
  first.reject(new Error('previous command'))
  await setImmediate()
  assert.deepEqual(statuses, [ready])
  close()
})

test('an attempt can become ready and fail once, even after the command resolves', async () => {
  const statuses = []
  let channel
  const close = connect(status => statuses.push(status), async receive => { channel = receive })
  await setImmediate()
  assert.deepEqual(statuses, [])
  channel(ready)
  channel(exited)
  channel(ready)
  assert.deepEqual(statuses, [ready, exited])
  close()
})

test('untyped IPC rejections never become Codex failure reasons', async () => {
  for (const reason of ['launch', { message: 'internal details' }, null]) {
    const statuses = []
    const close = connect(status => statuses.push(status), () => Promise.reject(reason))
    await setImmediate()
    assert.deepEqual(statuses, [{ state: 'failed', reason: 'transport' }])
    close()
  }
})

test('outside Tauri the app explains that a desktop connection is required', () => {
  const statuses = []
  const close = connect(status => statuses.push(status))
  assert.deepEqual(statuses, [{ state: 'failed', reason: 'desktop' }])
  close()
})
