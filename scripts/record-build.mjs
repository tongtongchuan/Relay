import { execFileSync } from 'node:child_process'
import { readdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import config from '../src-tauri/tauri.conf.json' with { type: 'json' }
import release from './codex-release.json' with { type: 'json' }
import { buildTarget, checkLayout, packageFor, sha256 } from './prepare-codex.mjs'

const formats = {
  linux: { deb: '.deb', appimage: '.AppImage' },
  win32: { nsis: '.exe' },
  darwin: { dmg: '.dmg' },
}

export async function installers(dir, platform, version) {
  const results = []
  if (!Object.hasOwn(formats, platform)) throw Error('Unsupported platform ' + platform)
  for (const [folder, suffix] of Object.entries(formats[platform])) {
    const entries = await readdir(join(dir, folder), { withFileTypes: true })
    const names = entries.filter(file => file.isFile() && file.name.endsWith(suffix)).map(file => file.name)
    if (names.length !== 1 || !names[0].includes('_' + version + '_')) {
      throw Error(`Expected one ${version} installer in ${folder}, found ${names.join(', ') || 'none'}`)
    }
    const path = folder + '/' + names[0]
    results.push({ path, sha256: await sha256(join(dir, path)) })
  }
  return results
}

if (import.meta.main) {
  const dir = 'src-tauri/target/release/bundle'
  const target = buildTarget()
  const codex = packageFor(target)
  await checkLayout('src-tauri/resources/codex', codex.target)
  const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim()
  const report = {
    commit: git('rev-parse', 'HEAD'),
    dirty: Boolean(git('status', '--porcelain')),
    relay: config.version,
    target,
    codex: { version: release.version, target: codex.target, archiveSha256: codex.sha256 },
    installers: await installers(dir, process.platform, config.version),
  }
  await writeFile(join(dir, 'build-info.json'), JSON.stringify(report, null, 2) + '\n')
  console.log(report)
}
