#!/usr/bin/env bash
# Build a relocatable x86-64 bundle using an installed or unpacked Debian/Ubuntu Qt stack.
set -euo pipefail
export LC_ALL=C.UTF-8
src=$(cd -- "$(dirname -- "$(realpath -- "$0")")/.." && pwd -P)
name=Relay-Linux-x86_64
out="$src/out"
build="$src/build-linux-package"
prefix=
jobs=4

usage() {
    cat <<'HELP'
Usage: scripts/package-linux.sh [options]
  --prefix DIR      Dependency prefix containing lib/x86_64-linux-gnu and share
  --system          Use /usr even if a local sysroot exists
  --build-dir DIR   Dedicated Ninja cache (default: build-linux-package)
  --output-dir DIR  Destination for bundle, .tar.gz and SHA-256 (default: out)
  --jobs N          Parallel compilation jobs (default: 4)
  -h, --help        Show this message

Without --prefix or --system the local .local/sysroot/usr is preferred when
.local/env exists. Existing output files are never replaced.
HELP
}
fail() { printf 'package-linux: %s\n' "$*" >&2; exit 1; }

while (($#)); do
    case "$1" in
        --system) prefix=/usr ;;
        -h|--help) usage; exit 0 ;;
        --prefix|--build-dir|--output-dir|--jobs)
            [[ $# -ge 2 && -n $2 ]] || fail "$1 requires a value"
            case "$1" in
                --prefix) prefix=$2 ;;
                --build-dir) build=$2 ;;
                --output-dir) out=$2 ;;
                --jobs) jobs=$2 ;;
            esac
            shift ;;
        *) fail "Unknown option '$1'. Run with --help." ;;
    esac
    shift
done

[[ $(uname -s -m) == 'Linux x86_64' ]] || fail 'A native Linux x86_64 build host is required.'
[[ $jobs =~ ^[1-9][0-9]*$ ]] || fail '--jobs requires a positive integer.'
if [[ -z $prefix ]]; then
    prefix=/usr
    if [[ -f $src/.local/env && -d $src/.local/sysroot/usr ]]; then
        prefix="$src/.local/sysroot/usr"
    fi
fi
prefix=$(realpath -e -- "$prefix")
build=$(realpath -m -- "$build")
out=$(realpath -m -- "$out")
lib="$prefix/lib/x86_64-linux-gnu"
qt="$lib/qt6"
[[ -r $lib/cmake/Qt6/Qt6Config.cmake ]] || fail "Qt 6 development files not found under $lib"
for tool in readelf tar gzip sha256sum cmp; do
    command -v "$tool" >/dev/null || fail "Missing tool: $tool"
done
for path in "$out/$name"{,.tar.gz,.tar.gz.sha256}; do
    [[ ! -e $path && ! -L $path ]] || fail "$path already exists. Choose another --output-dir."
done

# Never reconfigure the checkout's normal build or mix providers in one CMake cache.
key="$src|$prefix"
if [[ -d $build && -n $(find "$build" -mindepth 1 -maxdepth 1 -print -quit) ]]; then
    [[ -f $build/.relay-package && $(<"$build/.relay-package") == "$key" ]] ||
        fail "Choose an empty --build-dir for this checkout and dependency prefix."
fi
mkdir -p -- "$build" "$out"
printf '%s\n' "$key" > "$build/.relay-package"
stage=$(mktemp -d "$out/.relay-stage.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
bundle="$stage/$name"

# Build settings stay in this subshell. In particular, the app must not need the
# SDK's LD_LIBRARY_PATH, QML_IMPORT_PATH or Qt plugin paths at runtime.
(
    export PATH="$prefix/lib/qt6/bin:$prefix/bin:$PATH"
    export LD_LIBRARY_PATH="$lib"
    export CMAKE_PREFIX_PATH="$prefix"
    unset QT_PLUGIN_PATH QML_IMPORT_PATH QML2_IMPORT_PATH QT_QPA_PLATFORM_PLUGIN_PATH
    for tool in cmake ninja; do
        command -v "$tool" >/dev/null || fail "Missing tool: $tool"
    done
    cmake -S "$src" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF \
        -DQt6_DIR="$lib/cmake/Qt6" -DCMAKE_PREFIX_PATH="$prefix" \
        -DRELAY_USE_CMARK=ON -DRELAY_USE_KSYNTAX=ON \
        -DCMAKE_INSTALL_BINDIR=bin -DCMAKE_INSTALL_DATADIR=share \
        -DCMAKE_INSTALL_RPATH="\$ORIGIN/../lib" -DCMAKE_EXE_LINKER_FLAGS=-Wl,--disable-new-dtags
    for feature in CMARK KSYNTAX; do
        grep -q "RELAY_HAS_$feature" "$build/build.ninja" ||
            fail "Missing $feature dependencies. See docs/packaging.md."
    done
    cmake --build "$build" --parallel "$jobs"
    cmake --install "$build" --prefix "$bundle"
)

mkdir -p "$bundle"/{lib,plugins,qml,translations,share/relay/licenses}
cat > "$bundle/bin/qt6.conf" <<'CONF'
[Paths]
Prefix=..
Libraries=lib
Plugins=plugins
QmlImports=qml
Translations=translations
CONF
ln -s bin/relay "$bundle/Relay"

# Copy through any absolute symlinks to the host's runtime files. The QML
# modules and platform plugins are loaded dynamically, outside DT_NEEDED.
(
    cd "$qt/plugins"
    cp -rL --parents platforms/{libqoffscreen,libqxcb}.so platforms/libqwayland*.so \
        wayland-{decoration-client,graphics-integration-client,shell-integration} \
        xcbglintegrations platforminputcontexts/{libcompose,libibus}platforminputcontextplugin.so \
        sqldrivers/libqsqlite.so imageformats/{libqsvg,libqjpeg}.so iconengines/libqsvgicon.so \
        "$bundle/plugins"
    if [[ -e platforminputcontexts/libfcitx5platforminputcontextplugin.so ]]; then
        cp -L --parents platforminputcontexts/libfcitx5platforminputcontextplugin.so "$bundle/plugins"
    fi
    cd "$qt/qml"
    cp -rL --parents QML QtQml QtCore Qt/labs/{folderlistmodel,qmlmodels} \
        QtQuick/{qmldir,*.so,Window,Templates,Layouts,Dialogs,Shapes} \
        QtQuick/Controls/{Basic,impl,qmldir,*.so} "$bundle/qml"
)

# The unpacked SDK may use host packages for translations, licenses and
# optional input methods. Resolve them once at packaging time.
copy_first() {
    local dest=$1 source
    shift
    for source in "$@"; do
        if [[ -f $source ]]; then
            cp -L -- "$source" "$dest"
            return
        fi
    done
    fail "No source for $dest. Checked: $*"
}

for qm in qtbase_zh_CN.qm qtdeclarative_zh_CN.qm; do
    copy_first "$bundle/translations/$qm" {"$prefix",/usr}/share/qt6/translations/"$qm"
done

# Include feature libraries even if the linker dropped an unused entry via
# --as-needed. Use each library's SONAME instead of its development symlink.
for feature in Qt6Concurrent KF6SyntaxHighlighting cmark-gfm cmark-gfm-extensions; do
    file="$lib/lib$feature.so"
    soname=$(readelf -d "$file" | sed -nE 's/.*\(SONAME\).*\[([^]]+)\].*/\1/p')
    [[ $soname == lib*.so.* && $soname != */* ]] || fail "Invalid SONAME in $file"
    cp -L "$file" "$bundle/lib/$soname"
done

# Follow Qt's transitive dependencies. Include its small utility libraries and
# SQLite. Leave the graphics stack and C/C++ runtime on the target system.
licenses="$bundle/share/relay/licenses"
while :; do
    libraries=$(find "$bundle" -type f \( -name 'relay' -o -name '*.so*' \) -exec readelf -d {} + |
        sed -nE 's/.*\(NEEDED\).*\[([^]/]+)\].*/\1/p' | sort -u)
    copied=0
    while IFS= read -r library; do
        [[ -n $library && ! -f $bundle/lib/$library ]] || continue
        case "$library" in
            libQt6*) package= ;;
            libFcitx5Qt6*) package=fcitx5-frontend-qt6 ;;
            libsqlite3.so.0) package=libsqlite3-0 ;;
            libdouble-conversion.so.3) package=libdouble-conversion3 ;;
            libb2.so.1) package=libb2-1 ;;
            libmd4c.so.0) package=libmd4c0 ;;
            *) printf '%s\n' "$library"; continue ;;
        esac
        copy_first "$bundle/lib/$library" {"$lib",/usr/lib/x86_64-linux-gnu}/"$library"
        if [[ -n $package ]]; then
            copy_first "$licenses/$package.txt" {"$prefix",/usr}/share/doc/"$package"/copyright
        fi
        copied=1
    done <<< "$libraries" > "$bundle/share/relay/system-libraries.txt"
    (( copied )) || break
done

for license in LGPL-2 LGPL-2.1 LGPL-3 GPL-2 GPL-3 CC0-1.0; do
    copy_first "$licenses/$license" {"$prefix",/usr}/share/common-licenses/"$license"
done
copy_first "$licenses/qtbase.txt" {"$prefix",/usr}/share/doc/{qt6-base-dev,libqt6core6*}/copyright
copy_first "$licenses/qtdeclarative.txt" {"$prefix",/usr}/share/doc/{qt6-declarative-dev,libqt6qml6}/copyright
copy_first "$licenses/qtsvg.txt" {"$prefix",/usr}/share/doc/{qt6-svg-dev,libqt6svg6}/copyright
copy_first "$licenses/qtwayland.txt" {"$prefix",/usr}/share/doc/qt6-wayland/copyright
copy_first "$licenses/qttranslations.txt" {"$prefix",/usr}/share/doc/qt6-translations-l10n/copyright
copy_first "$licenses/cmark-gfm.txt" {"$prefix",/usr}/share/doc/libcmark-gfm{0*,-dev}/copyright
copy_first "$licenses/ksyntaxhighlighting.txt" {"$prefix",/usr}/share/doc/libkf6syntaxhighlighting6/copyright
cp "$src/LICENSE" "$licenses/Relay.txt"
cp -L "$src/assets/relay.svg" "$bundle/share/relay/"
cp "$src/docs/packaging.md" "$src/docs/agents.md" "$bundle/share/relay/"

# Exercise the bundle in a new home without access to build-time search paths.
mkdir -m 700 "$stage/home" "$stage/runtime"
for locale in zh_CN en; do
    env -i PATH=/usr/bin:/bin HOME="$stage/home" LANG=C.UTF-8 XDG_RUNTIME_DIR="$stage/runtime" \
        QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_FATAL_WARNINGS=1 \
        "$bundle/Relay" --language "$locale" --snapshot "$stage/$locale.png" --size 1280x800
    [[ -s $stage/$locale.png ]] || fail "Missing $locale snapshot."
done
if cmp -s "$stage/zh_CN.png" "$stage/en.png"; then
    fail 'The English and Simplified Chinese screenshots were identical.'
fi

(
    cd "$stage"
    tar --owner=0 --group=0 --numeric-owner -czf "$name.tar.gz" "$name"
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
)
for file in "$name" "$name.tar.gz" "$name.tar.gz.sha256"; do
    mv -nT -- "$stage/$file" "$out/$file"
    [[ ! -e $stage/$file ]] || fail "Output already exists: $out/$file"
done
printf 'Run: %s/Relay\nArchive: %s.tar.gz\nChecksum: %s.tar.gz.sha256\n' "$out/$name" "$out/$name" "$out/$name"
