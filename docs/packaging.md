# Desktop packages

## Prepare Codex

Follow the [development setup](../CONTRIBUTING.md#run-the-desktop-app) on the
target OS. Both `pnpm dev` and `pnpm build` prepare the official standalone
Codex package. Run `pnpm codex:prepare` to check the package on its own.

The [release manifest](../scripts/codex-release.json) pins a version, asset
name and SHA-256 digest for each target. Linux uses the musl archive even when
Relay is built with the GNU toolchain. Preparation checks
`.cache/codex/<version>/<asset>` before downloading with `gh release download`.
To prepare Codex offline, put the matching archive at that path.

Preparation checks the licenses, verifies the archive before extraction, then
checks the package metadata and executable helpers. It replaces
`src-tauri/resources/codex/` only after validation. If a cached archive fails
verification, check the pin and replace that archive with the official file.

## Build installers

Run `pnpm build` on the target OS. To build a test package from a Git
checkout, follow [the acceptance guide](acceptance.md). Its
`pnpm package:test` command also writes `build-info.json` beside the format
directories under `src-tauri/target/release/bundle/`. If the
[manual workflow](../.github/workflows/desktop.yml) is available on your
default branch, it can run the same build and store the record with its
artifacts.

| Platform | Output directories |
| --- | --- |
| Windows | `nsis` |
| macOS | `macos` and `dmg` |
| Linux | `deb` and `appimage` |

See [local files](install.md#local-files) for the data folder on each system.

Linux builds need `patchelf`. On a host without FUSE, you can run
`NO_STRIP=1 APPIMAGE_EXTRACT_AND_RUN=1 pnpm build`. The
[Linux bundle configuration](../src-tauri/tauri.linux.conf.json) places Codex
outside `usr/lib` because linuxdeploy changes ELF files there and invalidates
the digest of the bundled `bwrap`. Both formats must use the same destination.
The Rust build reads that destination from the configuration.

## Verify an installer

On Linux, run `bash scripts/check-linux-bundles.sh` after building both formats.
It locates the Codex manifest in each extracted package and verifies that the
actual directory maps to `resources/codex` in that format's Tauri configuration.
It compares the files and licenses with the prepared copies and checks the
owner, group and other execute bits on every Codex file, including new helpers.

1. Launch Relay on a machine without a system Codex CLI. Check the version
   in the sidebar against the manifest. Hover over it to see the platform.
2. Before sending a message, click **Reconnect** next to the version. Confirm
   that the old process exits and a new one starts.
3. Stop the bundled Codex process. Verify that Relay explains the interruption
   and **Try again** reconnects.
4. Cancel the folder picker once. Then choose a disposable folder whose
   path contains spaces and non-ASCII characters. Select it again and confirm
   that only one workspace appears. [Configure a test provider](chat.md),
   send two messages and verify streamed replies and retained context.
5. Add a second workspace, then switch back to the first. Quit Relay and
   check that the child process exits. Reopen Relay and verify that the
   first workspace is selected and the provider is still available. The
   edit form should leave the key field empty.
6. In a disposable copy of the unpacked app, move the bundled Codex directory
   aside. Launch the copy and check that Relay reports the missing executable.

### Check chat isolation and recovery

Use two disposable Responses endpoints A and B that accept the same model
ID. Give A a second model ID. Use synthetic keys and a test workspace.

1. Send a unique marker to A. Hold its reply open after the first words.
   Select B in the composer. Check that a blank chat opens in the same
   workspace. Send B a different marker. Inspect the requests at both
   endpoints for the correct model and key. B must never receive A's marker.
2. While both replies stream, select A and click **Stop reply**. Verify that
   the partial text stays visible and B can finish. Select A's other model
   and send a follow-up. Check that A receives its previous context.
3. Set B as the default provider. Type a different draft in each chat and
   close the window immediately after typing. Reopen Relay. Verify the
   selected chat, both drafts, partial text and model choices. Send the
   drafts and verify that each endpoint receives only its own context.
4. During another reply, end the bundled Codex process. Reconnect and check
   that the request count stays unchanged. After history loads, click
   **Retry message** once and check that one new request arrives.
5. Change A's base URL and supply a new key. Reopen the old chat and verify
   that it remains readable and cannot send to the new address.

## Update the Codex version

1. Select a [Codex release](https://github.com/openai/codex/releases). Replace
   the tag in the command below with the new tag. Set the manifest's
   `version` to the release number. For each target, record the asset name
   and the 64 hex digits following `sha256:`.

   ```sh
   gh api repos/openai/codex/releases/tags/rust-v0.178.0 \
     --jq '.assets[] | select(.name | startswith("codex-app-server-package-")) | [.name, .digest] | @tsv'
   ```

2. Compare the server and helper layout with the checks in
   [prepare-codex.mjs](../scripts/prepare-codex.mjs). Keep the directory
   structure and executable permissions intact.
3. Review upstream licenses and notices for Codex and the bundled helpers.
   Update the [license files](../src-tauri/resources/licenses) and
   `licenses.sha256` entries as needed, then set `licenses.reviewedFor` to the
   reviewed version. Preparation detects stale versions and changed files.
   Checking upstream terms remains a manual step.
4. Run the [automated checks](../CONTRIBUTING.md#test-a-change), rebuild the
   packages and repeat the installer checks.

## Third-party notices

The package contains a `resources/licenses` folder. Look under the
installation directory on Windows, the app's `Contents/Resources` on macOS
or the product directory under `usr/lib` in the Linux package. Keep this
folder with the executable.

- The [Codex notices](../src-tauri/resources/licenses) cover Codex and its
  bundled helpers. The release manifest pins the reviewed files.
- [Notice preparation](../scripts/prepare-notices.mjs) builds
  `Relay-licenses.txt` before bundling. It includes the Relay license,
  Vite's notices for the shipped frontend and the normal Cargo dependency
  graph for that target. It groups identical license texts and includes
  versioned crate links. Build tools and test fixtures have separate graphs.
- Some crates omit workspace files from their published archives. The
  [reviewed copies](../scripts/licenses) include
  [dlopen2](https://github.com/OpenByteDev/dlopen2/blob/cc80e4a0a90d499b677fdf7743699b4b3a43a989/LICENSE),
  [webview2-rs](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE),
  [clipboard-win](https://github.com/DoumanAsh/clipboard-win/blob/a71229f8eab05000491982a0e6b4b3e66b3e0c6c/LICENSE),
  [objc2](https://github.com/madsmtm/objc2/blob/d7d2fa23ceaa5e6096c923b081040e5d81b3b9df/LICENSE.md)
  and the [Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/)
  used by `selectors`. The two `libappindicator` crates share license files.
  The `alloc-stdlib` workspace license matches the copy in `alloc-no-stdlib`.

When updating dependencies, review missing or changed notices against the
versions in the lockfiles. Check the final package for additional libraries
introduced by platform bundling tools and review their distribution terms
before publishing.

## Release verification

Record OS signing results separately from Git signatures and checksums.
The test workflow requests no release credentials.

- For Windows, configure [Tauri Windows signing](https://v2.tauri.app/distribute/sign/windows/)
  with the publisher's certificate and timestamp service. Run
  [Get-AuthenticodeSignature](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.security/get-authenticodesignature)
  on the installer and installed Relay executable. Check for a valid signature
  and the expected publisher.
- For macOS, follow [Tauri macOS signing](https://v2.tauri.app/distribute/sign/macos/)
  and [Apple's notarization process](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).
  A direct distribution build needs the appropriate Developer ID identity
  and separate notarization credentials. Verify each bundled executable,
  including the Codex helpers. Run `codesign --verify --deep --strict --verbose=2`
  on the app, `spctl --assess --type execute --verbose` on the installed app
  and `xcrun stapler validate` on the stapled artifact.
- For Linux, record how the distributor authenticates the final files. The
  SHA-256 file hashes alone do not establish a publisher's identity.

Keep credentials outside the repository. Regenerate the build record after
any step that changes installer bytes. Keep unsigned or unverified packages
identified as test builds.
