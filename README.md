# Relay

[简体中文](docs/README.zh-CN.md)

Relay is a native desktop workbench for running coding agents in local projects. Run Codex, Pi and ACP agents in parallel, organize sessions by folder and browse files alongside the conversation. The application uses C++20, Qt Quick and SQLite.

![Two sessions in the Atlas workspace with the file browser open](docs/workspace-en.png)

## Open a folder

Extract the Linux archive and keep its directory intact. Launch Relay from the parent directory.

```sh
./Relay-Linux-x86_64/Relay --language en
```

1. Install and sign in to your preferred CLI in a terminal. Choose **Open folder** on the welcome screen or pass a trusted folder to `relay`. Each folder is one workspace. Reopening it returns to its last selected session.
2. Check the program path under **Settings**. The default executable names are `codex`, `pi` and `acp-agent`. For OpenCode, set the ACP program to its absolute path and enter `acp` in the arguments field.
3. Expand a folder in the sidebar to switch sessions. Choose **New session** to use the current agent or click **+** beside any folder to choose an agent there. Each session has its own conversation, draft, model and permissions. Type `@` to insert a relative file path or `/` for shortcuts.
4. Use the menu beside the session title to rename, pin, complete or archive that session. Other sessions keep running. Use **History** to find a message or restore an archived session.
5. Sessions in one workspace share the same files. Select a file in the right panel to preview its current contents. Press `F5` to refresh the file list and the open file.
6. When an agent reports edits, choose **View changes** above the message box to inspect its latest patch for that session. Use the file counter to switch between changed files. This preview is read-only and can differ from what is on disk.

Use `Ctrl+N` or `Ctrl+T` to start a session. `Ctrl+Tab` and `Ctrl+Shift+Tab` cycle through sessions in the current folder. `Ctrl+W` closes an open preview. Otherwise, it archives the idle session if another session is open in that folder.

Relay starts Codex with a read-only sandbox by default. Pi limits tools in read-only mode and can still access files outside the workspace. ACP programs manage their own permissions and require consent in Relay. Your CLI may send prompts, source code and tool results to its configured provider. The [agent guide](docs/agents.md) describes each integration.

## Preferences and data

Relay follows the system language by default. Choose **Settings → Language** to switch between English, Simplified Chinese and the system preference. User messages and agent output keep their original language. The command line accepts `--language en`, `--language zh_CN` and `--language system`.

The SQLite file contains workspace paths, transcripts, drafts, tool output and the latest session patch in plain text. On Linux its default location is `~/.local/share/Relay/Relay/workspace.sqlite`. QSettings stores layout, language and CLI preferences. Keep each CLI's own session data for context recovery. A second launch forwards the selected folder to the existing window.

### Upgrading from an earlier database format

Relay stops at startup if it finds an incompatible database. It leaves the data in place and does not migrate it. Quit all copies of Relay and back up the entire Relay data directory. Move `workspace.sqlite` and any companion files such as `workspace.sqlite-wal`, `workspace.sqlite-shm` or `workspace.sqlite-journal` together to another directory. Restart Relay to create an empty database. To read your history, use the earlier version of Relay with a copy of the backup in a separate user profile.

## Build from source

[Build and test (Simplified Chinese)](docs/build.md) · [Linux packaging](docs/packaging.md) · [Project structure](docs/architecture.md)

Use CMake 3.22+, Ninja, a C++20 compiler and Qt 6.8+ with Quick, Quick Controls 2, Concurrent, Network, SQL, the SQLite driver, SVG support, Linguist Tools and Qt Test. The desktop preset uses cmark-gfm with extensions and KF6 Syntax Highlighting when available. Select `qt-only` to exercise the Qt fallback.

```sh
cmake --preset desktop
cmake --build --preset desktop --parallel 4
ctest --preset desktop
./build-desktop/relay --language en
```

Use `Ctrl+/` for shortcuts, `Ctrl+K` for history, `Ctrl+L` for the composer and `Ctrl+,` for settings. Use Command on macOS. The native window frame, input method and font rasterization depend on the OS. Testing for this release covered Linux. Windows and macOS builds still need on-device verification.

The layout and conversational presentation take inspiration from [Paseo](https://github.com/getpaseo/paseo). See the [font and icon licenses](assets/fonts) for Inter, Noto Sans SC, JetBrains Mono and Lucide.
