import assert from 'node:assert/strict'
import test from 'node:test'
import messages from '../src/messages.json' with { type: 'json' }

function messagePaths(value: unknown, path: string[] = []): string[] {
  const name = path.join('.')
  if (typeof value === 'string') {
    assert.ok(path.length >= 2, `Missing message group for ${name}`)
    assert.ok(value.trim(), `Empty translation for ${name}`)
    return [name]
  }
  assert.ok(value && typeof value === 'object' && !Array.isArray(value), `Invalid group ${name}`)
  return Object.entries(value).flatMap(([key, child]) => {
    assert.match(key, /^[a-z][a-zA-Z0-9]*$/)
    return messagePaths(child, [...path, key])
  })
}

test('English and Chinese UI messages share the same grouped keys and have nonempty text', () => {
  assert.deepEqual(messagePaths(messages.zh).sort(), messagePaths(messages.en).sort())
})
