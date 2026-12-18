import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { buildTarget } from './prepare-codex.mjs'

const root = dirname(import.meta.dirname)
const read = path => readFileSync(path, 'utf8').trim()

// Follow normal dependencies for the target, excluding build and test tools.
function dependencies({ packages, resolve }) {
  const nodes = new Map(resolve.nodes.map(node => [node.id, node]))
  const ids = new Set([resolve.root])
  for (const id of ids) {
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some(kind => kind.kind === null)) ids.add(dep.pkg)
    }
  }
  ids.delete(resolve.root)
  return packages.filter(pkg => ids.has(pkg.id))
}

function licenseFiles(pkg) {
  const dir = dirname(pkg.manifest_path)
  return readdirSync(dir, { withFileTypes: true })
    .filter(file => file.isFile() && /^(licen[cs]e|unlicense|notice|copyright|copying)([-_.]|$)/i.test(file.name))
    .map(file => join(dir, file.name)).sort()
}

// These crates publish their licenses at the workspace root, outside the
// packaged crate. Sources for the reviewed copies are in docs/packaging.md.
function workspaceLicense(pkg, packages) {
  const copy = file => [join(import.meta.dirname, 'licenses', file)]
  if (pkg.repository === 'https://github.com/madsmtm/objc2' && pkg.license?.includes('MIT')) {
    return copy('objc2-LICENSE.md')
  }
  function sibling(name) {
    const source = packages.find(p => p.name === name && p.license === pkg.license)
    if (!source) throw Error(`Review missing workspace license for ${pkg.name}`)
    return licenseFiles(source)
  }
  switch (pkg.name + '@' + pkg.version) {
    case 'dlopen2@0.8.2':
    case 'dlopen2_derive@0.4.3': return copy('dlopen2-LICENSE')
    case 'clipboard-win@5.5.0': return copy('clipboard-win-LICENSE')
    case 'webview2-com@0.39.1':
    case 'webview2-com-macros@0.8.1':
    case 'webview2-com-sys@0.39.1': return copy('webview2-rs-LICENSE')
    case 'selectors@0.41.0': return copy('MPL-2.0')
    case 'alloc-stdlib@0.3.0': return sibling('alloc-no-stdlib')
    case 'libappindicator-sys@0.10.0': return sibling('libappindicator')
    default: throw Error(`Review missing license for ${pkg.name} ${pkg.version}`)
  }
}

export function rustNotices(metadata) {
  const packages = dependencies(metadata)
  const groups = new Map()
  for (const pkg of packages) {
    let files = licenseFiles(pkg)
    if (!files.length) files = workspaceLicense(pkg, packages)
    const text = files.map(read).join('\n\n')
    if (!text) throw Error(`Empty license for ${pkg.name}`)
    if (!groups.has(text)) groups.set(text, [])
    groups.get(text).push(`${pkg.name} ${pkg.version} (${pkg.license}) https://crates.io/crates/${pkg.name}/${pkg.version}`)
  }
  return [...groups].map(([text, crates]) => crates.sort().join('\n') + '\n\n' + text).sort().join('\n\n')
}

if (import.meta.main) {
  const metadata = JSON.parse(execFileSync('cargo', [
    'metadata', '--locked', '--format-version', '1', '--manifest-path', 'src-tauri/Cargo.toml',
    '--filter-platform', buildTarget(),
  ], { cwd: root, maxBuffer: 32 * 1024 * 1024 }))
  const frontend = read(join(root, 'dist/frontend-licenses.md'))
  const notices = [read(join(root, 'LICENSE')), frontend, '# Rust dependencies', rustNotices(metadata)]
  writeFileSync(join(root, 'src-tauri/resources/licenses/Relay-licenses.txt'), notices.join('\n\n') + '\n')
}
