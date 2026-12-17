import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { constants, createReadStream, existsSync } from 'node:fs'
import { access, mkdir, mkdtemp, readFile, rename, rm } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import release from './codex-release.json' with { type: 'json' }

const root = resolve(import.meta.dirname, '..')

export function packageFor(triple) {
  // Codex distributes static musl executables for both Linux hosts.
  const target = triple.replace(/-unknown-linux-gnu$/, '-unknown-linux-musl')
  if (!Object.hasOwn(release.targets, target)) {
    throw new Error(`No pinned Codex package for ${triple}`)
  }
  return {
    target,
    file: `codex-app-server-package-${target}.tar.gz`,
    digest: release.targets[target],
  }
}

export async function verify(file, expected) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  if (hash.digest('hex') !== expected) {
    throw new Error(`Codex SHA-256 mismatch. Remove ${file} and retry.`)
  }
}

export async function checkLayout(dir, target) {
  const pkg = JSON.parse(await readFile(join(dir, 'codex-package.json'), 'utf8'))
  if (pkg.version !== release.version || pkg.target !== target || pkg.variant !== 'codex-app-server') {
    throw new Error(`Expected Codex app-server ${release.version} for ${target}`)
  }
  const binaries = ['bin/codex-app-server', 'bin/codex-exec-server', 'bin/codex-code-mode-host', 'codex-path/rg']
  if (target.includes('linux')) binaries.push('codex-resources/bwrap')
  const windows = target.includes('windows')
  if (windows) binaries.push('codex-resources/codex-command-runner', 'codex-resources/codex-windows-sandbox-setup')
  for (const binary of binaries) {
    await access(join(dir, binary + (windows ? '.exe' : '')), constants.X_OK)
  }
}

async function prepare() {
  const triple = process.env.TAURI_ENV_TARGET_TRIPLE ??
    execFileSync('rustc', ['-vV'], { encoding: 'utf8' }).match(/^host: (.+)$/m)[1]
  const { target, file, digest } = packageFor(triple)
  const cache = join(root, '.cache', 'codex', release.version)
  const archive = join(cache, file)
  const destination = join(root, 'src-tauri', 'resources', 'codex')
  await mkdir(cache, { recursive: true })
  const temp = await mkdtemp(join(cache, 'prepare-'))
  try {
    const cached = existsSync(archive)
    const source = cached ? archive : join(temp, file)
    if (!cached) {
      execFileSync('gh', ['release', 'download', `rust-v${release.version}`, '--repo', 'openai/codex',
        '--pattern', file, '--output', source], { stdio: 'inherit' })
    }
    await verify(source, digest)
    if (!cached) await rename(source, archive)
    execFileSync('tar', ['-xzf', archive, '-C', temp], { stdio: 'inherit' })
    await checkLayout(temp, target)
    await rm(destination, { recursive: true, force: true })
    await rename(temp, destination)
    console.log(`Verified Codex ${release.version} (${target})`)
  } finally {
    await rm(temp, { recursive: true, force: true })
  }
}

if (import.meta.main) await prepare()
