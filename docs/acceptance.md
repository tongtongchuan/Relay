# Desktop acceptance checks

Build the assigned commit on each native platform. Record **build**,
**installed behavior** and **release signing** separately. Use a disposable
OS account or VM, an empty local folder and synthetic messages. Keep your
personal CLI profile and provider credentials out of the test.

## Build the assigned commit

Start from a fresh checkout at the exact commit supplied for review. If
the maintainer supplies a Git bundle, put it outside the checkout. Use a
clean clone with the required base commit and run the following commands,
substituting the local bundle path. Verification lists any missing base.

```sh
git bundle verify ../relay.bundle
git fetch ../relay.bundle HEAD
git switch --detach FETCH_HEAD
```

Compare the full SHA with the assignment. Check the GPG signature against the
expected signer using the public key obtained through a trusted channel.
Follow the [native prerequisites](../CONTRIBUTING.md#run-the-desktop-app).

```sh
git rev-parse HEAD
git verify-commit HEAD
git status --short
pnpm install --frozen-lockfile
pnpm codex:prepare
pnpm check
pnpm test
pnpm test:codex
pnpm package:test
```

Run the [browser checks](../CONTRIBUTING.md#test-a-change) during shared
regression testing. On Linux, also run `bash scripts/check-linux-bundles.sh`.
The browser tests simulate Tauri IPC. Use the actual installed application
for the native checks below.

Keep `src-tauri/target/release/bundle/build-info.json` and the installers
listed in it. Expect the assigned commit, `dirty: false`, the intended CPU
and the pinned [Codex package](../scripts/codex-release.json). If several
installers from different builds are present, move old ones aside and
rebuild. Compare the final file hash to the record before installing.

| System | Artifact | Calculate SHA-256 from the bundle directory |
| --- | --- | --- |
| Windows | NSIS | `Get-FileHash -Algorithm SHA256 .\nsis\*.exe` |
| macOS | DMG | `shasum -a 256 dmg/*.dmg` |
| Linux | Debian and AppImage | `sha256sum deb/*.deb appimage/*.AppImage` |

Use a clean test account without a CLI installation on PATH. For upgrade
testing, prepare a separate profile with the previous accepted build. Keep
the same account and workspace through the upgrade.

## Local test providers

Run `pnpm test:providers` on the machine running Relay. Leave it running
throughout the checks, including restarts and upgrades. It prints two
loopback addresses, synthetic keys and model IDs. A new server picks a new
port. Enter each printed base URL exactly, including the provider path.
The server accepts only the indicated synthetic key for each route. No
external account is required. Stop it with Ctrl+C when finished.

1. [Install and launch](install.md) the package. Follow the
   [startup and folder checks](packaging.md#verify-an-installer). Before
   choosing a folder, confirm that **New chat** is disabled. Add A and B
   from the terminal output. Leave both models off the text-only list.
2. Send `A_ONLY slow` to A. The first text should show A and **marker
   present**. The final part is delayed for 30 seconds. Switch to B and
   confirm that a blank chat opens in the same folder. Send `B_ONLY`.
   Check that B completes independently. Stop A. Its partial text stays
   visible. The terminal should report no unexpected key or cross-provider
   marker. Continue A with `alternate` and check the model and marker.
3. In A, send the exact word `approve`. The test endpoint requests the
   fixed command `echo Relay-approval-test`. Inspect the effective policy.
   If Codex prompts, switch to B and confirm only A shows the approval.
   Return to A and cancel or decline it. Repeat with **Allow once** after
   reviewing the command and folder. The server should acknowledge the
   decision. Record the policy if it prevents a prompt.
4. In B, paste and drag a small PNG. Preview and remove one, send the other
   and check that the reply says **image**. Set a model to text-only and
   verify the attachment control is disabled. Copy a reply and check the
   clipboard. Change the language, theme and window size while composing a
   draft. Check that focus and text survive. Exercise the
   [keyboard shortcuts](chat.md#appearance-and-shortcuts).
5. Send another slow request and end the Codex child process mid-reply.
   Check that the partial reply survives. Reconnect and watch the terminal.
   No new request should appear until you explicitly retry. Verify that one
   retry produces one new request. Finish the
   [isolation and recovery checks](packaging.md#check-chat-isolation-and-recovery)
   in a separate test profile before retiring either provider.
6. Save distinct drafts, including an image, in two chats. Select the first
   workspace again. Close Relay and confirm its child exits. Install the
   candidate over the previous build or replace the AppImage. Reopen and
   check the selected workspace and chat, settings, history, model, image
   and both drafts. Send a follow-up. Expect the correct marker and no
   request for a new key. Record both source commits, even if the displayed
   version is unchanged.

## Native checks

| Platform | Expected result |
| --- | --- |
| Windows | Setup handles WebView2 availability. Start launches the app. Paths with a drive letter, spaces and Unicode round-trip. At high DPI the composer and approvals remain usable. Inspect the profile directory and `.key` ACLs with `Get-Acl` without reading the key. Access is restricted to the current user. No console window appears and the child exits with Relay. |
| macOS | The copy in Applications launches from Finder after the DMG is ejected. Command shortcuts and clipboard images work. Switching away and reactivating the app keeps the active chat and draft. Check signatures of nested programs and notarization separately. |
| Linux | Test both package formats on X11 and Wayland. Verify the desktop launcher where installed, WebKitGTK startup, clipboard and drag and drop, executable permissions, Codex sandbox helpers and child exit. Record extracted runs, FUSE mounts and package-manager installs separately. |

## Report results

Include the commit, OS version, CPU, Relay and Codex versions, build record,
installer digest, previous build for upgrades and which checks passed, failed
or were skipped. Report [release verification](packaging.md#release-verification)
separately. For a failure, include reproducible steps and the expected and
observed behavior. Redact user data and credentials from screenshots and logs.
