# Linux x86_64 离线包

下载 `Relay-Linux-x86_64.tar.gz` 和同名 `.sha256`，在下载目录运行以下命令。程序使用包内的 Qt、QML、插件和字体，移动时保留整个目录。直接运行 `Relay` 打开日常工作区，`--demo` 打开内存演示数据。

```sh
sha256sum -c Relay-Linux-x86_64.tar.gz.sha256
tar -xzf Relay-Linux-x86_64.tar.gz
./Relay-Linux-x86_64/Relay --demo
```

桌面环境自动选择 Wayland 或 X11。必要时可在命令前加 `QT_QPA_PLATFORM=wayland` 或 `QT_QPA_PLATFORM=xcb`。Git、GPG 和各智能体的命令行程序使用本机安装与凭据。离线演示和截图无需这些程序或开发环境。

## 构建

在 Linux x86_64 上准备 C++20 编译器、CMake 3.22 以上、Ninja、binutils、GNU coreutils、diffutils、tar 和 gzip。脚本按 Debian / Ubuntu 的 `lib/x86_64-linux-gnu` 目录结构查找 Qt 6.8 以上的动态库、开发文件、QML 模块和插件。将依赖事先安装到系统或解包到独立目录，打包过程不下载依赖。

在 Ubuntu 26.04 上，构建所需的开发包与运行模块包括以下各组。

- 基础工具包括 `build-essential cmake ninja-build binutils`。
- Qt 开发文件和翻译工具包括 `qt6-base-dev qt6-declarative-dev qt6-svg-dev qt6-tools-dev qt6-tools-dev-tools qt6-l10n-tools`。
- Qt 运行时包括 `qt6-qpa-plugins qt6-wayland qt6-svg-plugins libqt6sql6-sqlite qt6-translations-l10n`。
- QML 基础模块包括 `qml6-module-qtcore qml6-module-qtqml qml6-module-qtqml-models qml6-module-qtqml-workerscript qml6-module-qt-labs-folderlistmodel qml6-module-qt-labs-qmlmodels`。
- Qt Quick 模块包括 `qml6-module-qtquick qml6-module-qtquick-window qml6-module-qtquick-controls qml6-module-qtquick-templates qml6-module-qtquick-dialogs qml6-module-qtquick-layouts qml6-module-qtquick-shapes`。
- Markdown 和语法高亮使用 `libcmark-gfm-dev libcmark-gfm-extensions-dev libkf6syntaxhighlighting-dev`。

在仓库根目录运行 `./scripts/package-linux.sh`。检测到 `.local/env` 和 `.local/sysroot/usr` 时，脚本优先使用该前缀，其他情况下使用 `/usr`。脚本不执行 `.local/env`。依赖前缀允许通过符号链接复用同版本的系统文件。缺少的 Qt 翻译、版权声明和运行库会从系统安装中查找。

```sh
./scripts/package-linux.sh --system --build-dir build-package-system --output-dir out/system
./scripts/package-linux.sh --prefix "$HOME/relay-sdk/usr" --jobs 4 \
    --build-dir build-package-sdk --output-dir out/sdk
```

默认构建缓存为 `build-linux-package/`，产物位于 `out/`。同一源码目录和依赖前缀可以重复使用专用缓存。切换依赖前缀时另选构建目录。为避免覆盖已有文件，二次打包时请指定新的 `--output-dir`。查看全部参数可用 `./scripts/package-linux.sh --help`。

## 验证与部署范围

打包脚本在独立的临时 HOME 中清空开发环境变量，以 Qt 的 offscreen 平台和软件渲染分别生成简体中文与英文的 `--snapshot`。两个版本都能生成截图且内容不同时，才发布目录、压缩包和校验文件。解压后可以用以下命令复查。

```sh
test_home=$(mktemp -d)
env -i PATH=/usr/bin:/bin HOME="$test_home" XDG_RUNTIME_DIR="$test_home" LANG=C.UTF-8 \
    QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software QT_FATAL_WARNINGS=1 \
    ./Relay-Linux-x86_64/Relay --snapshot "$test_home/relay.png" --size 1400x900
file "$test_home/relay.png"
```

实际验证环境为 Ubuntu 26.04.1 LTS x86_64、glibc 2.43、Qt 6.10.2。已从独立依赖目录构建，在包含中文和空格的目录中解压并运行无显示器截图。X11 与 Wayland 插件随包提供。另外验证了 Wayland 桌面、分数缩放和 XWayland 下的 XCB 后端。原生 X11 会话及其他发行版尚未实测。

建议在与目标机器兼容的系统上构建。宿主系统仍需提供兼容的 glibc、C++ 运行时、ICU、图形驱动、字体渲染和窗口系统库。包内 `share/relay/system-libraries.txt` 列出了程序、插件与随包动态库直接引用的外部 ELF 库。此清单不包含由显卡驱动或系统库进一步加载的依赖。

## 运行时文件

- `Relay` 是指向 `bin/relay` 的相对链接。可执行文件使用相对 RPATH，`bin/qt6.conf` 指向包内的 `plugins/`、`qml/` 和 `translations/`。启动程序不会改写子进程的动态库搜索路径。
- `lib/` 包含可替换的 Qt 6 动态库、Qt Concurrent、SQLite、cmark-gfm 及扩展、KF6 Syntax Highlighting。替换时保持 SONAME 与 ABI 兼容。更换 Qt 版本时请同步更新同一版本的插件和 QML 模块。
- `plugins/` 和 `qml/` 提供 Qt Quick Dialogs、Basic 控件、SVG、SQLite、输入法以及 offscreen、XCB、Wayland 支持。`translations/` 包含 Qt Base 和 Qt Declarative 的简体中文翻译。
- 字体和图标资源随可执行程序内嵌。`share/relay/licenses/` 保存字体、图标及随包第三方库的许可和版权说明。智能体配置与部署指南位于 `share/relay/`。
