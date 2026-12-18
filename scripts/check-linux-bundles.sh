#!/usr/bin/env bash
# linuxdeploy must not patch the official Codex executables, especially bwrap.
set -euo pipefail
cd "$(dirname "$0")/.."
bundles="$PWD/src-tauri/target/release/bundle"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

dpkg-deb -x "$bundles"/deb/*.deb "$work/deb"
(cd "$work" && "$bundles"/appimage/*.AppImage --appimage-extract >/dev/null)

unique_parent() {
  local root=$1 marker=$2
  local -a matches
  mapfile -d '' -t matches < <(find "$root" -type f -name "$marker" -printf '%h\0')
  if (( ${#matches[@]} != 1 )); then
    echo "Expected one $marker in $root, found ${#matches[@]}" >&2
    return 1
  fi
  printf '%s\n' "${matches[0]}"
}

check_bundle() {
  local format=$1 root=$2 runtime destination source licenses
  runtime=$(unique_parent "$root" codex-package.json)
  destination=${runtime#"$root"}
  # Verify the observed destination independently of the launcher's lookup.
  source=$(node -p '
    const [format, destination] = process.argv.slice(1)
    const { linux } = require("./src-tauri/tauri.linux.conf.json").bundle
    linux[format]?.files?.[destination] ?? ""
  ' "$format" "$destination")
  if [[ "$source" != "resources/codex" ]]; then
    echo "Unexpected Codex path in $format. No mapping from $destination to resources/codex in tauri.linux.conf.json" >&2
    return 1
  fi
  licenses=$(unique_parent "$root" codex-LICENSE)
  local prepared="src-tauri/$source"
  diff -qr "$prepared" "$runtime"
  diff -qr src-tauri/resources/licenses "$licenses"

  # Compare owner, group and other execute bits, including future helpers.
  local file before after
  find "$prepared" -type f -printf '%P\0' | while IFS= read -r -d '' file; do
    before=$(stat -c %a "$prepared/$file")
    after=$(stat -c %a "$runtime/$file")
    if (( (8#$before & 0111) != (8#$after & 0111) )); then
      echo "Execute permissions changed in $format for $file ($before -> $after)" >&2
      return 1
    fi
  done
}

check_bundle deb "$work/deb"
check_bundle appimage "$work/squashfs-root"
