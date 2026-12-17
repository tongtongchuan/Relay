# Relay

Relay is a desktop client for the Codex app-server on Windows, macOS and Linux.
The current build opens a connection window. It starts the bundled process, shows
the version reported by Codex, and lets you reconnect if the process stops.
Connecting does not sign in or send a model request.

## Build from source

Install Node.js 24 LTS, pnpm 12.28.0, stable Rust with rustfmt and Clippy, the
[Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS,
and GitHub CLI (`gh`). Use a native x64 or ARM64 environment with `tar` on PATH.
Linux builds also need `patchelf` for AppImage packaging.

```sh
pnpm install --frozen-lockfile
pnpm codex:prepare
pnpm dev
```

The preparation step downloads the [official standalone package](https://github.com/openai/codex/releases)
with `gh release download`. A developer needs an authenticated GitHub CLI for
the download. An installed Relay needs neither `gh` nor a system Codex CLI.
For offline builds, place the matching archive in
`.cache/codex/<version>/codex-app-server-package-<target>.tar.gz`. Version,
targets, and SHA-256 digests are pinned in [codex-release.json](scripts/codex-release.json).
Linux uses the musl archive even when building Relay with a GNU toolchain.

Both development and release builds verify the archive before extracting it.
The directory `src-tauri/resources/codex/` is regenerated. Preserve the
package layout when updating the pin, including the helpers beside the server.
Bundled license files are in [resources/licenses](src-tauri/resources/licenses).

## Checks

```sh
pnpm check
pnpm test
pnpm test:codex
```

The first two commands cover TypeScript, Rust formatting and Clippy, package
validation and protocol tests. Run `pnpm codex:prepare` before `pnpm test:codex`.
That check starts the real server twice with an isolated data directory to
exercise handshake, reconnection and shutdown. No provider credentials are needed.

## Native packages

Run `pnpm build` on the target OS. Installers are under
`src-tauri/target/release/bundle/`. The manual **Build desktop installers**
workflow also builds the three targets and retains the installers as workflow
artifacts.

On Linux the Codex package lives in `usr/libexec/relay/codex` so linuxdeploy
leaves its executables intact. After building both formats, run
`bash scripts/check-linux-bundles.sh` to compare their contents and executable
permissions against the verified package.

| Platform | Package | Relay's private Codex home |
| --- | --- | --- |
| Windows | NSIS installer | `%LOCALAPPDATA%\io.github.tongtongchuan.relay\codex` |
| macOS | App and DMG | `~/Library/Application Support/io.github.tongtongchuan.relay/codex` |
| Linux | Debian package and AppImage | `$XDG_DATA_HOME/io.github.tongtongchuan.relay/codex`, typically under `~/.local/share` |

To check an installer, launch it on a machine without a separate Codex CLI.
Verify that the window reports the pinned version. Click **Reconnect** and
check that the previous process exits. Stop the bundled server, then use
**Try again** to reconnect. Quit Relay and check that no child remains.
