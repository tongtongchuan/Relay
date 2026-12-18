# Contributing to Relay

## Run the desktop app

Use a native x64 or ARM64 environment. Install Node.js 24 LTS, pnpm 12.28.0,
stable Rust with rustfmt and Clippy, and the
[Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.
Make sure `tar` is on PATH. The first download of Codex uses an authenticated
GitHub CLI (`gh`). You can also [supply a cached archive](docs/packaging.md#prepare-codex).

Run these commands from the repository root.

```sh
pnpm install --frozen-lockfile
pnpm dev
```

Tauri runs `pnpm codex:prepare` before starting Vite and the desktop app.
The sidebar reports the bundled version. Use the desktop window for
[workspace and provider setup](docs/chat.md). A standalone browser has no
connection to the Rust process.

## Test a change

```sh
pnpm check
pnpm test
pnpm codex:prepare
pnpm test:codex
```

- `pnpm check` type-checks the app and Node tests separately, then runs
  rustfmt and Clippy.
- `pnpm test` covers package validation, connection retries, chat updates,
  settings, file permissions, request routing and error translations. It
  mounts the workspace hooks in a test DOM to check selection, parallel turns,
  approval routing, image drafts and paginated history. Layout tests cover
  focus and text selection across resizes, sidebar visibility, shortcuts
  during startup and Escape in dialogs and native select controls.
  Other tests cover text composition, link filtering and expired requests.
  It also runs the Relay token command with synthetic credentials. On Linux
  it checks install paths.
- `pnpm test:codex` starts the bundled executable with fresh data directories.
  It checks the handshake, reconnection and shutdown. The workspace tests
  use two loopback Responses endpoints and synthetic keys. They inspect the
  actual requests after a key rotation, an interrupt, a model change and a
  restart with a different default provider. They also check history cursors,
  retired providers and recovery of an image-only message after clearing the
  image cache. No provider account is needed. You can skip
  preparation if you already ran `pnpm dev` with the pinned version.

For installer changes, follow the [packaging checks](docs/packaging.md#verify-an-installer)
on the target OS.

## Name translation keys

Group UI text by feature in `src/messages.json`. Use lower camel case and
name each key for its purpose. For example, `providerForm.nameLabel` labels
the field, `providerForm.namePlaceholder` shows an example, and
`providerForm.baseUrlChangeWarning` explains the effect of editing the URL.
Use `actions` for shared commands such as `actions.cancel`.

Keep the same key paths in English and Chinese. For labels looked up by
code, keep the serialized code as the final key, including hyphens in
Codex policies such as `policy.approval.on-request`. Rust tests check
these keys against Relay enums and the supported Codex policy codes.

Use `{maxImages}`, `{maxMiB}` and `{maxSide}` for image limits in any
translation group. Relay supplies the values from `src/image-limits.json`
when it loads each language. Tests check for unresolved placeholders.

## Submit a change

Write documentation and code comments in English. Keep downloaded binaries and
local data out of Git. Sign commits with GPG (`git commit -S`) and use `gh` for
GitHub operations. In the pull request, identify the platforms and checks you ran.
