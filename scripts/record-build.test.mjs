import assert from 'node:assert/strict'
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { installers } from './record-build.mjs'

test('each platform records just its own installers and hashes the final bytes', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'relay-build-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const cases = {
    linux: ['deb/Relay_0.1.0_amd64.deb', 'appimage/Relay_0.1.0_amd64.AppImage'],
    win32: ['nsis/Relay_0.1.0_x64-setup.exe'],
    darwin: ['dmg/Relay_0.1.0_aarch64.dmg'],
  }
  for (const path of Object.values(cases).flat()) {
    await mkdir(join(dir, path.split('/')[0]))
    await writeFile(join(dir, path), 'abc')
  }
  for (const [platform, paths] of Object.entries(cases)) {
    const results = await installers(dir, platform, '0.1.0')
    assert.deepEqual(results, paths.map(path => ({
      path, sha256: 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    })))
  }
  await assert.rejects(installers(dir, 'darwin', '0.2.0'), /Expected one/)
  await writeFile(join(dir, 'nsis/old.exe'), 'stale')
  await assert.rejects(installers(dir, 'win32', '0.1.0'), /Expected one/)
})
