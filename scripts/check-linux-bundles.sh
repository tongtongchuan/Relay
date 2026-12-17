#!/usr/bin/env bash
# linuxdeploy must not patch the official Codex executables, especially bwrap.
set -euo pipefail
cd "$(dirname "$0")/.."
bundles="$PWD/src-tauri/target/release/bundle"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

dpkg-deb -x "$bundles"/deb/*.deb "$work/deb"
(cd "$work" && "$bundles"/appimage/*.AppImage --appimage-extract >/dev/null)

for root in "$work/deb" "$work/squashfs-root"; do
  runtime="$root/usr/libexec/relay/codex"
  diff -qr src-tauri/resources/codex "$runtime"
  for file in "$runtime"/bin/* "$runtime"/codex-resources/bwrap "$runtime"/codex-path/rg; do
    if [[ ! -x "$file" ]]; then
      echo "Missing execute permission on $file" >&2
      exit 1
    fi
  done
done
