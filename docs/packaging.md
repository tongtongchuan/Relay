# Linux x86_64 offline bundle

Download `Relay-Linux-x86_64.tar.gz` and its `.sha256` file. From the download directory, verify the archive, extract it and start Relay.

```sh
sha256sum -c Relay-Linux-x86_64.tar.gz.sha256
tar -xzf Relay-Linux-x86_64.tar.gz
./Relay-Linux-x86_64/Relay
```

Keep the directory intact when moving it. Relay loads Qt, QML modules, plugins and fonts from the bundle. On first launch, choose **Open folder** to create a workspace.

The desktop environment selects Wayland or X11 automatically. If necessary, prefix the launch command with `QT_QPA_PLATFORM=wayland` or `QT_QPA_PLATFORM=xcb`. Relay uses the host's Git, GPG and agent CLIs and their existing credentials. The welcome screen snapshot works without those programs or a development environment.

## Build the bundle

Use a Linux x86_64 host with a C++20 compiler, CMake 3.22 or later, Ninja, binutils, GNU coreutils, diffutils, tar and gzip. The script looks for Qt 6.8 or later, including shared libraries, development files, QML modules and plugins, in the Debian and Ubuntu `lib/x86_64-linux-gnu` layout. Install the dependencies or unpack them into a separate prefix before packaging. The script runs offline.

| Ubuntu 26.04 dependency group | Packages |
| --- | --- |
| Build tools | `build-essential cmake ninja-build binutils` |
| Qt development and translation tools | `qt6-base-dev qt6-declarative-dev qt6-svg-dev qt6-tools-dev qt6-tools-dev-tools qt6-l10n-tools` |
| Qt runtime | `qt6-qpa-plugins qt6-wayland qt6-svg-plugins libqt6sql6-sqlite qt6-translations-l10n` |
| QML | `qml6-module-qtcore qml6-module-qtqml qml6-module-qtqml-models qml6-module-qtqml-workerscript qml6-module-qt-labs-folderlistmodel qml6-module-qt-labs-qmlmodels` |
| Qt Quick | `qml6-module-qtquick qml6-module-qtquick-window qml6-module-qtquick-controls qml6-module-qtquick-templates qml6-module-qtquick-dialogs qml6-module-qtquick-layouts qml6-module-qtquick-shapes` |
| Markdown and syntax highlighting | `libcmark-gfm-dev libcmark-gfm-extensions-dev libkf6syntaxhighlighting-dev` |

Run `./scripts/package-linux.sh` from the repository root. If both `.local/env` and `.local/sysroot/usr` exist, the script prefers the local prefix. Otherwise it uses `/usr`. The script checks for `.local/env` without executing it. The dependency prefix may contain symlinks to system files of the same version. The script checks the system installation for missing Qt translations, copyright notices and runtime libraries.

```sh
./scripts/package-linux.sh --system --build-dir build-package-system --output-dir out/system
./scripts/package-linux.sh --prefix "$HOME/relay-sdk/usr" --jobs 4 \
    --build-dir build-package-sdk --output-dir out/sdk
```

The default build directory is `build-linux-package/` and the default output directory is `out/`. Reuse the build directory only with the same source directory and dependency prefix. Choose a new `--output-dir` for each run to avoid overwriting files. Run `./scripts/package-linux.sh --help` for all options.

## Verify the package

The packaging script runs the application in a temporary home directory with development environment variables cleared. It uses Qt's offscreen platform and software rendering to capture the welcome screen in English and Simplified Chinese. It produces the bundle, archive and checksum only if both snapshots succeed and their contents differ.

To check an extracted archive, run the following commands from its parent directory.

```sh
test_home=$(mktemp -d)
env -i PATH=/usr/bin:/bin HOME="$test_home" XDG_RUNTIME_DIR="$test_home" LANG=C.UTF-8 \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_FATAL_WARNINGS=1 \
    ./Relay-Linux-x86_64/Relay --snapshot "$test_home/relay.png" --size 1400x900
file "$test_home/relay.png"
```

Previous packaging tests used Ubuntu 26.04.1 LTS x86_64, glibc 2.43 and Qt 6.10.2. They covered a separate dependency prefix, extraction into a path containing spaces and Chinese characters, headless snapshots, Wayland, fractional scaling and XCB under XWayland. The package includes both X11 and Wayland plugins. Native X11 and other distributions still need verification.

Build on a system compatible with the target host. The host supplies compatible versions of glibc, the C++ runtime, ICU, graphics drivers, font rendering and window system libraries. `share/relay/system-libraries.txt` lists external ELF libraries referenced directly by the executable, plugins and bundled libraries. Drivers and system libraries may load additional dependencies.

## Runtime files

- `Relay` is a relative symlink to `bin/relay`. The executable uses a relative RPATH. `bin/qt6.conf` points to the bundled `plugins/`, `qml/` and `translations/` directories. The launcher preserves the library search paths of child processes.
- `lib/` contains replaceable shared libraries for Qt 6, Qt Concurrent, SQLite, cmark-gfm and its extensions, and KF6 Syntax Highlighting. Replacements must retain compatible SONAMEs and ABIs. When upgrading Qt, update plugins and QML modules to the same version.
- `plugins/` and `qml/` provide Qt Quick Dialogs, Basic controls, SVG, SQLite, input methods and support for offscreen, XCB and Wayland. `translations/` contains Simplified Chinese translations for Qt Base and Qt Declarative.
- Relay embeds its own Simplified Chinese translations, fonts and icons in the executable. `share/relay/licenses/` contains license and copyright notices for fonts, icons and bundled third-party libraries. `share/relay/` includes the agent and deployment guides.
