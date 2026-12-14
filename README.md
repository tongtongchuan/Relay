# Relay

[简体中文](docs/README.zh-CN.md)

Relay is a native desktop workbench for running coding agents in local projects. Work with Codex, Pi and ACP agents in parallel, review changes and create Git worktrees in one window. The application uses C++20, Qt Quick and SQLite.

![Relay in English with a conversation, agent activity and a file tree](docs/preview-en.png)

## Try it

Extract the Linux archive and keep its directory intact. Launch the in-memory demo from the parent directory.

```sh
./Relay-Linux-x86_64/Relay --demo --language en
```

Select a file in **Changes** to review a patch. Send **Run tests** to try an approval or **Show code** to view a code block. The sample projects play scripted events. **Opening a real folder enables real operations even in a temporary session.**

## Use a local project

1. Install and sign in to your preferred CLI in a terminal. Start Relay without `--demo` to keep your workspace.
2. Use **Add project** or pass a trusted folder to `relay`. Check the program path under **Settings**. The default executable names are `codex`, `pi` and `acp-agent`. For OpenCode, set the ACP program to its absolute path and enter `acp` in the arguments field.
3. Use the plus button in the tab bar to add another agent. Each tab has a draft, model choice and independent conversation. Type `@` to insert a relative file path or `/` to see workspace commands. Use **History** to find a message or restore a closed tab.
4. Tabs in one workspace share files. For independent checkouts, use the branch menu to create a Git worktree in a sibling directory. Staging and unstaging affect the actual repository. Commits require a configured OpenPGP signing key and a Git identity.
5. The command tab runs a non-interactive program directly with your user permissions. Use double quotes around arguments containing spaces. The command field does not interpret shell pipelines or redirects.

Relay starts Codex with a read-only sandbox by default. Pi limits tools in read-only mode and can still access files outside the project. ACP programs manage their own permissions and require consent in Relay. Your CLI may send prompts, source code and tool results to its configured provider. The [agent guide](docs/agents.md) describes each integration.

## Preferences and data

Choose **Settings → Language** to switch between English, Simplified Chinese and the system preference. User messages and actual agent output keep their original language. The command line accepts `--language en`, `--language zh_CN` and `--language system`.

The SQLite file contains project paths, transcripts, drafts, tool output and the latest session patch in plain text. On Linux its default location is `~/.local/share/Relay/Relay/workspace.sqlite`. QSettings stores layout, language and CLI preferences. Quit the app before making a backup and retain each CLI's own session data for context recovery. A second launch forwards the selected folder to the existing window.

## Build from source

[Build and test](docs/build.md) · [Linux packaging](docs/packaging.md) · [Project structure](docs/architecture.md) (guides in Simplified Chinese)

Use CMake 3.22+, Ninja, a C++20 compiler and Qt 6.8+ with Quick, Quick Controls 2, Concurrent, Network, SQL, the SQLite driver, SVG support, Linguist Tools and Qt Test. Install Git for repository tests. The desktop preset uses cmark-gfm with extensions and KF6 Syntax Highlighting when available. Select `qt-only` to exercise the Qt fallback.

```sh
cmake --preset desktop
cmake --build --preset desktop --parallel 4
ctest --preset desktop
./build-desktop/relay --demo --language en
```

Use `Ctrl+/` for shortcuts, `Ctrl+K` for history, `Ctrl+L` for the composer and `Ctrl+,` for settings. Use Command on macOS. The native window frame, input method and font rasterization depend on the OS. Testing for this release covered Linux. Windows and macOS builds still need on-device verification.

The layout and conversational presentation take inspiration from [Paseo](https://github.com/getpaseo/paseo). See the [font and icon licenses](assets/fonts) for Inter, Noto Sans SC, JetBrains Mono and Lucide.
