import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { rustNotices } from './prepare-notices.mjs'

test('notices include transitive target dependencies and fail on missing license text', t => {
  const root = mkdtempSync(join(tmpdir(), 'relay-notices-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const packages = ['app', 'a', 'b', 'tools'].map(id => {
    mkdirSync(join(root, id))
    return { name: id, id, version: '1.0.0', license: 'MIT', manifest_path: join(root, id, 'Cargo.toml') }
  })
  const dependency = (pkg, kind = null) => ({ pkg, dep_kinds: [{ kind }] })
  const metadata = { packages, resolve: { root: 'app', nodes: [
    { id: 'app', deps: [dependency('a'), dependency('tools', 'build')] },
    { id: 'a', deps: [dependency('b'), dependency('tools', 'dev')] },
    { id: 'b', deps: [] },
  ] } }
  writeFileSync(join(root, 'a', 'LICENSE-MIT'), 'Shared notice')
  assert.throws(() => rustNotices(metadata), /missing license for b/)
  writeFileSync(join(root, 'b', 'LICENSE'), 'Shared notice')
  const text = rustNotices(metadata)
  assert.match(text, /a 1.0.0/)
  assert.match(text, /b 1.0.0/)
  assert.equal(text.match(/Shared notice/g)?.length, 1)
  assert.ok(!text.includes('tools') && !text.includes(root))
})
