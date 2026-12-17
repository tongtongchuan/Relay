import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { cp, mkdir, mkdtemp, rm, unlink, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { checkLayout, checkLicenses, packageFor, verify } from './prepare-codex.mjs'
import release from './codex-release.json' with { type: 'json' }

test('each native target resolves to a pinned platform archive', () => {
  for (const arch of ['aarch64', 'x86_64']) {
    for (const host of ['apple-darwin', 'pc-windows-msvc', 'unknown-linux-gnu']) {
      const pkg = packageFor(`${arch}-${host}`)
      const target = `${arch}-${host.replace('gnu', 'musl')}`
      assert.deepEqual(pkg, { target, ...release.targets[target] })
      assert.match(pkg.sha256, /^[a-f0-9]{64}$/)
      assert.match(pkg.asset, /^[a-zA-Z0-9_-]+\.tar\.gz$/)
      assert.ok(pkg.asset.includes(target))
    }
  }
  assert.throws(() => packageFor('universal-apple-darwin'), /No pinned/)
})

test('a version bump or a missing or changed license requires review', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'relay-licenses-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  await cp(join(import.meta.dirname, '../src-tauri/resources/licenses'), dir, { recursive: true })
  await checkLicenses(dir, release.version)
  await assert.rejects(checkLicenses(dir, 'next'), /Review bundled licenses/)
  const notice = join(dir, 'codex-NOTICE')
  await writeFile(notice, 'unreviewed')
  await assert.rejects(checkLicenses(dir, release.version), /SHA-256 mismatch.*codex-NOTICE/)
  await unlink(notice)
  await assert.rejects(checkLicenses(dir, release.version), /ENOENT.*codex-NOTICE/)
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
