import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { checkLayout, packageFor, verify } from './prepare-codex.mjs'
import release from './codex-release.json' with { type: 'json' }

test('each native target resolves to a pinned platform archive', () => {
  for (const arch of ['aarch64', 'x86_64']) {
    for (const host of ['apple-darwin', 'pc-windows-msvc', 'unknown-linux-gnu']) {
      const pkg = packageFor(`${arch}-${host}`)
      assert.match(pkg.digest, /^[a-f0-9]{64}$/)
      assert.equal(pkg.file, `codex-app-server-package-${arch}-${host.replace('gnu', 'musl')}.tar.gz`)
    }
  }
  assert.throws(() => packageFor('universal-apple-darwin'), /No pinned/)
})

test('a corrupt cached archive fails verification', async () => {
  const hash = createHash('sha256').update('test').digest('hex')
  await assert.rejects(verify(import.meta.filename, hash), /SHA-256 mismatch/)
})

test('a package with the wrong version or a missing helper cannot be staged', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'relay-test-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const target = 'x86_64-unknown-linux-musl'
  const manifest = join(dir, 'codex-package.json')
  await writeFile(manifest, JSON.stringify({ variant: 'codex-app-server', target, version: 'old' }))
  await assert.rejects(checkLayout(dir, target), /Expected Codex/)
  await writeFile(manifest, JSON.stringify({ variant: 'codex-app-server', target, version: release.version }))
  await mkdir(join(dir, 'bin'))
  for (const name of ['codex-app-server', 'codex-code-mode-host', 'codex-exec-server']) {
    await writeFile(join(dir, 'bin', name), '', { mode: 0o755 })
  }
  await assert.rejects(checkLayout(dir, target), /rg/)
})
