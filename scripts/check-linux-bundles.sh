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
  local format=$1 root=$2 runtime expected licenses file
  runtime=$(unique_parent "$root" codex-package.json)
  expected=$(node -p '
    const { linux } = require("./src-tauri/tauri.linux.conf.json").bundle
    const files = linux[process.argv[1]].files
    Object.keys(files).find(path => files[path] === "resources/codex")
  ' "$format")
  if [[ "$runtime" != "$root$expected" ]]; then
    echo "Unexpected Codex path in $format. Expected $expected, found ${runtime#"$root"}" >&2
    return 1
  fi
  licenses=$(unique_parent "$root" codex-LICENSE)
  diff -qr src-tauri/resources/codex "$runtime"
  diff -qr src-tauri/resources/licenses "$licenses"
  for file in "$runtime"/bin/* "$runtime"/codex-resources/bwrap "$runtime"/codex-path/rg; do
    if [[ ! -x "$file" ]]; then
      echo "Missing execute permission on $file" >&2
      exit 1
    fi
  done
}

check_bundle deb "$work/deb"
check_bundle appimage "$work/squashfs-root"
