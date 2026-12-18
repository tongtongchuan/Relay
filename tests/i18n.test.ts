import assert from 'node:assert/strict'
import test from 'node:test'
import { createElement as h } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { Language, useTranslations } from '../src/i18n.ts'
import limits from '../src/image-limits.json' with { type: 'json' }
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
    assert.match(key, name === 'policy.approval' ? /^[a-z]+(-[a-z]+)*$/ : /^[a-z][a-zA-Z0-9]*$/)
    return messagePaths(child, [...path, key])
  })
}

test('English and Chinese UI messages share the same grouped keys and have nonempty text', () => {
  assert.deepEqual(messagePaths(messages.zh).sort(), messagePaths(messages.en).sort())
})

test('loading translations preserves the original templates in both languages', () => {
  for (const { images } of Object.values(messages)) {
    assert.match(images.limitsHint, /\{maxImages\}/)
    assert.match(images.limitsHint, /\{maxMiB\}/)
  }
})

test('all translation groups resolve placeholders and show the configured image limits', () => {
  function Hints() {
    const translations = useTranslations()
    assert.doesNotMatch(JSON.stringify(translations), /\{[^{}"]+\}/)
    const { messages, failures } = translations
    return [messages.images.limitsHint, failures.imageLimit, failures.invalidImage].join('|')
  }
  for (const locale of ['en', 'zh'] as const) {
    const copy = renderToStaticMarkup(h(Language, { value: locale }, h(Hints)))
    const [picker, sizeError, formatError] = copy.split('|')
    for (const hint of [picker, sizeError]) {
      assert.ok(hint.includes(String(limits.maxImages)))
      assert.ok(hint.includes(limits.maxMiB + ' MiB'))
    }
    assert.ok(formatError.includes(String(limits.maxSide)))
  }
})
