# Install and maintain Relay

Choose the installer for your operating system and CPU. Relay includes Codex.
You need a local folder, a Responses API provider, an API key and a model ID.
You can run Relay without installing the Codex CLI, Node.js or Rust.

## Install or update

Get the installer from a trusted distributor. Compare its SHA-256 with the
value supplied for that file. For a test build, use the
[build record](acceptance.md#build-the-assigned-commit). A hash identifies
the file. Verify the publisher separately before installing.

| System | Steps |
| --- | --- |
| Windows | Run the NSIS `.exe` installer. Follow the setup prompts and open Relay from Start. Setup may need network access to install the WebView2 runtime. |
| macOS | Open the `.dmg`, drag Relay to Applications, eject the disk image and open Relay from Finder. |
| Debian or Ubuntu | From the download directory, run `sudo apt install ./Relay_0.1.0_amd64.deb` with the actual file name. Open Relay from the applications menu. |
| Linux AppImage | Make the downloaded file executable in its properties, then open it. If FUSE is unavailable, run the file with `--appimage-extract-and-run`. |

For an update, close Relay, including any running replies. Keep the same OS
account. Install the new package or replace the AppImage. Check that your
workspace, chats, drafts and providers are still available. Keep a private
backup of important data before changing versions.

On first launch, wait for the Codex version in the sidebar, then
[choose a folder and set up a provider](chat.md#start-a-conversation).
Codex can access local files according to its settings. Start with a folder
you are comfortable sharing with your selected provider.

## Local files

| System | Application data folder |
| --- | --- |
| Windows | `%LOCALAPPDATA%\io.github.tongtongchuan.relay` |
| macOS | `~/Library/Application Support/io.github.tongtongchuan.relay` |
| Linux | `$XDG_DATA_HOME/io.github.tongtongchuan.relay`, usually `~/.local/share/io.github.tongtongchuan.relay` |

Within that folder, Relay stores provider settings, plaintext API keys,
drafts and images under `profile`. Codex keeps its own history and
configuration under `codex`. To customize Codex, close Relay and edit
`codex/config.toml` in this folder. See [local data and recovery](chat.md#local-data-and-recovery)
for details. Treat backups as sensitive.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Relay cannot find or start Codex | Reinstall the complete package. The executable and helpers must stay together. On Linux, check that the location allows execution. |
| The app cannot open on Linux | Check GTK 3 and WebKitGTK 4.1 availability. Install the Debian package through APT so it can resolve dependencies. For an AppImage, try the extraction option above. |
| The window cannot connect or a reply stops | Select **Try again**. Check the chat after history loads before choosing **Retry message**. A reconnect does not resend your message. |
| The provider rejects a request | Check the base URL, Responses support, exact model ID and key under **Providers**. Changing the address requires a new key and a new chat. |
| A draft cannot be saved | Check free space and access to the data folder. Keep the window open while you fix the problem, then retry saving. |
| An OS trust check blocks installation | Verify the source and request a signed build from the distributor. Keep system protection enabled. |

When reporting a problem, include the OS, CPU, Relay and Codex versions,
the visible error and steps to reproduce it. Omit keys, private paths,
conversation contents and personal files.

## Remove Relay or reset local data

1. Close Relay. Uninstall it in Windows Settings, remove the app from
   Applications on macOS, use `sudo apt remove relay` for the Debian package
   or remove the AppImage.
2. To keep local chats and settings for a reinstall, keep the data folder.
   To reset Relay, first move that folder to a private backup location.
   Start Relay once to check that it opens with an empty profile.
3. Delete the backup only when you no longer need the saved history,
   drafts, images, settings or keys. To invalidate an API key, revoke it
   with the provider. Removing local files cannot erase provider-side data.

Leave your chosen workspace folders and the standalone CLI's configuration
alone. They may contain unrelated projects and conversations.
