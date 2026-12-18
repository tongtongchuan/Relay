import assert from 'node:assert/strict'
import { once } from 'node:events'
import test from 'node:test'
import { testProviders } from './test-providers.mjs'

test('loopback providers reject mixed credentials and history and return a synthetic image reply', async t => {
  const errors = t.mock.method(console, 'error', () => {})
  t.mock.method(console, 'log', () => {})
  const server = testProviders().listen(0, '127.0.0.1')
  t.after(() => server.close())
  await once(server, 'listening')
  async function request(key, text) {
    const input = [{ role: 'user', content: [{ type: 'input_text', text }, { type: 'input_image' }] }]
    return fetch(`http://127.0.0.1:${server.address().port}/A/v1/responses`, {
      method: 'POST', headers: { Authorization: 'Bearer synthetic-' + key },
      body: JSON.stringify({ model: 'vision', input }),
    })
  }
  assert.equal((await request('B', 'A_ONLY')).status, 401)
  assert.equal((await request('A', 'B_ONLY')).status, 400)
  assert.equal(errors.mock.callCount(), 2)
  const reply = await request('A', 'A_ONLY')
  assert.equal(reply.status, 200)
  assert.match(await reply.text(), /A \/ vision \/ marker present \/ image \/ done/)
  assert.match(await (await request('A', 'approve')).text(), /echo Relay-approval-test/)
})
