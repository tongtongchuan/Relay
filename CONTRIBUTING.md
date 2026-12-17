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
Wait for the window to report the bundled version. Opening the Vite URL in a
browser only shows the desktop connection prompt.

## Test a change

```sh
pnpm check
pnpm test
pnpm codex:prepare
pnpm test:codex
```

- `pnpm check` type-checks the app and Node tests separately, then runs
  rustfmt and Clippy.
- `pnpm test` covers package validation, frontend retries, connection errors
  and the initialization protocol. On Linux it also checks install paths.
- `pnpm test:codex` starts the prepared official executable twice with an
  isolated data directory. It checks the handshake, reconnection and shutdown
  without provider credentials. Skip the preparation step if you already ran
  `pnpm dev` with the current Codex version.

For installer changes, follow the [packaging checks](docs/packaging.md#verify-an-installer)
on the target OS.

## Submit a change

Write documentation and code comments in English. Keep downloaded binaries and
local data out of Git. Sign commits with GPG (`git commit -S`) and use `gh` for
GitHub operations. In the pull request, identify the platforms and checks you ran.
