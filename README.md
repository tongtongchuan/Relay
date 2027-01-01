# Relay

Relay is a local desktop client for the Codex CLI. It manages projects, sessions, timelines, approvals, and queued work while leaving authentication, model catalogues, configuration, and conversation history to Codex.

Relay does not require `codex login`. Existing Codex authentication through CLI sign-in, API keys, or a custom provider is used unchanged; Relay never stores credentials.

The product and architecture specification is maintained alongside this repository as a separate `DESIGN.md` document and is intentionally not tracked here.

## Choosing a Codex home

Open **Settings → Codex**. Under **CODEX_HOME**, choose an existing folder or enter an absolute path (including `~/…`), then select **Save and restart**. Choose **Save** to postpone the switch until the next launch. Closing the window keeps Relay running. Until you quit, even new conversations and **Detect again** use the current folder.

The saved folder takes priority over the `CODEX_HOME` environment variable Relay inherits at startup. **Restore default** clears the saved choice. Without an override or environment variable, Relay uses `~/.codex`. Relay only sets the variable for its Codex child processes.

Each home has its own `relay/relay-independent.sqlite3` database for projects, conversations, drafts, search and workspace preferences. A new home starts with an empty sidebar. Switch back to see the original records. Relay leaves existing Codex files, work folders and earlier development databases in place. Theme, language and CLI path are shared. Relay keeps these preferences, the home selection, attachments and logs in its application data directory.

If a selected home or database is unavailable, Relay asks you to choose another folder, restore the default or quit before it starts Codex. Only the implicit default home is created automatically. Relay also checks the home reported by Codex before syncing conversations. If a custom CLI wrapper overrides `CODEX_HOME`, configure it to use Relay’s selected folder.

## Working in the composer

Type `/` to see commands, `@` to find a path or `$` to select an available skill. Use the arrow keys and Enter or Tab to choose, or Escape to dismiss. Unrecognized slash commands are sent as text.

- `/plan` toggles Plan mode. `/plan <task>` enables it and starts a turn. While a task is running, you can change the reasoning effort for the next turn. Model, permissions and Plan mode stay locked.
- `/goal <objective>` starts or updates a goal. Use `/goal` to view it and `/goal pause`, `/goal resume`, `/goal edit` or `/goal clear` to manage it. Pausing lets the current turn finish. A fork keeps its inherited goal idle until you send a message or explicitly activate the goal. Relay remembers that choice across restarts.
- `/model` and `/permissions` use the same settings as the composer. `/status`, `/skills` and `/mcp` open temporary panels. In `/status`, **Last recorded** shows the most recent context usage available for the reopened conversation. **Live** updates as Codex reports new readings. The percentage uses the context limit supplied by Codex. Account quotas appear separately.
- `/new` selects the draft in the current scope. `/fork` copies the conversation history and settings. `/compact` compacts an idle conversation.

During a turn, press Ctrl/Cmd+Enter to steer. Queued messages run one per turn, before automatic goal continuation. Interruptions and failures pause delivery. Review any changed access or working folder before resuming. Closing to the tray keeps the queue. Quitting or restarting discards it, including after a crash. If delivery was uncertain, Relay keeps a receipt for checking the conversation. Check it before sending again to avoid duplicates.

Expand **Worked** to see how requests were handled, including repeated approvals and questions. Relay saves each request's category and outcome with the thread and turn IDs. These records omit commands, answers, form contents and URLs. Older turns can only show the records Relay collected.

## When Codex is unavailable

Open **Read-only workspace** from the setup screen to copy drafts and search locally indexed text, including archived conversations. Indexed text can be incomplete. Reconnect Codex to load the full history or send messages.

## Development

Prerequisites:

- Node.js 24 or newer and pnpm 12 or newer
- Rust 1.95 or newer
- Tauri 2 system dependencies for your platform
- `codex-cli` 0.179.0 or newer

```bash
pnpm install
pnpm tauri dev
```

Useful checks:

```bash
pnpm typecheck
pnpm test
pnpm lint
cargo test --manifest-path src-tauri/Cargo.toml
```

The TypeScript IPC bindings are generated from the Rust domain types:

```bash
cargo run --manifest-path src-tauri/Cargo.toml --bin export_bindings
```

Relay targets `codex-cli 0.179.0` as its protocol baseline. When upgrading Codex, regenerate and diff the app-server protocol before changing the narrow adapters under `src-tauri/src/codex/`:

```bash
codex app-server generate-json-schema --experimental --out /tmp/codex-schema
```

## Release signing

The release workflow uses Tauri updater artifacts. Before publishing a release:

1. Generate an updater signing key pair with `pnpm tauri signer generate -w ~/.tauri/relay.key`.
2. Store the private key and password as `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in GitHub Actions secrets.
3. Replace the placeholder `pubkey` and release repository URL in `src-tauri/tauri.release.conf.json` with the generated public key and the real release endpoint.
4. Confirm the `latest.json` updater manifest is attached to the draft GitHub Release before publishing it.

The release workflow validates the updater configuration and signing secret before packaging, so a tag build fails fast while any placeholder values remain.

The release workflow builds a Linux x64 AppImage + deb, a macOS universal dmg, and a Windows x64 NSIS installer. Code signing and Apple notarization can be added to the same workflow when certificates are available.
