# 构建和验证

## 依赖

- CMake 3.22 或更高版本、Ninja、支持 C++20 的编译器。
- Qt 6.8 或更高版本，包含 Quick、Quick Controls 2、SQL、Concurrent、Network 和 Linguist Tools。运行时需要 SQLite 驱动、SVG 插件、Basic 控件样式、Quick Dialogs 及其 QML 依赖。Qt 文件选择器的中文文字来自 `qtbase_zh_CN.qm` 和 `qtdeclarative_zh_CN.qm`。
- 测试需要 Qt Test。使用 Git 2.28 或更新版本运行临时仓库测试，有 GnuPG 时额外验证临时 OpenPGP 密钥签名。
- 安装 cmark-gfm 及其 extensions、KF6 Syntax Highlighting 可以使用 GFM 和语言专用语法高亮。未找到可选依赖时，使用 Qt Markdown 和通用高亮。Linux 依赖包名详见[打包指南](packaging.md)。

## 用同一套预设构建

先让 CMake 找到与编译器匹配的 Qt SDK。可以设置 `CMAKE_PREFIX_PATH`，也可以给第一条命令加上 `-DCMAKE_PREFIX_PATH=/path/to/Qt/6.x/kit`。

```sh
cmake --preset desktop
cmake --build --preset desktop --parallel 4
ctest --preset desktop

cmake --preset qt-only
cmake --build --preset qt-only --parallel 4
ctest --preset qt-only
```

这两个预设分别使用 `build-desktop` 和 `build-qt-only`。如果需要其他生成器，可使用独立构建目录。

```sh
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --config Release --parallel 4
ctest --test-dir build -C Release --output-on-failure
```

| 平台 | 工具链 | desktop 预设的启动命令 |
| --- | --- | --- |
| Linux | GCC 或 Clang | `./build-desktop/relay --demo` |
| Windows | 在相应的 MSVC 开发终端或 MinGW 环境里使用匹配的 Qt SDK | `.\build-desktop\relay.exe --demo` |
| macOS | Apple Clang 与 Qt macOS SDK | `./build-desktop/relay.app/Contents/MacOS/relay --demo` |

Windows 及 macOS 的命令用于说明构建路径。本次实机验证只覆盖 Linux。

## 测试范围

默认套件使用临时目录、本地 Git 仓库和合成的 JSONL 消息。交互测试在 Qt offscreen 平台和软件渲染器下运行，包含 100%、125% 和 200% 缩放。截图位于 `build-desktop/tests/relay-*.png`，覆盖 1400×900、1280×800、1152×720 和 800×600。需要定位问题时，可按名称单独执行。

```sh
ctest --preset desktop -R '^(agents|taskprocess|instance)$'
ctest --preset desktop -R '^(repository|repository_ui|filetree|transcript)$'
ctest --preset desktop -R '^(workbench|translations|scaling_.*)$'
```

可选的 CLI 测试使用 PATH 里的实际程序、独立的临时 HOME 和监听本机回环地址的合成模型。它清除继承的凭据环境变量，给每个客户端写入临时配置。缺失的程序会标记为跳过。此测试会执行外部 CLI，请只在可信的环境运行。

```sh
cmake --preset desktop -DRELAY_TEST_LOCAL_CLIS=ON
cmake --build --preset desktop --target relay_cli_smoke
ctest --preset desktop -R '^local_clis$' -V
```

Linux 验证使用 Codex 0.177.3、Pi 1.10.0 和 OpenCode 1.19.6。每个程序以两个独立进程完成两轮对话，测试会话 ID、第二轮的历史内容、流式增量与最终正文。Kimi Code 2.8.1 在创建 ACP 会话时要求登录，覆盖这一错误提示。上述测试使用合成响应，未调用线上模型。可在下次配置时传入 `-DRELAY_TEST_LOCAL_CLIS=OFF` 关闭。

## 翻译维护

中文是源语言。C++ 可见文本使用 `tr()`，固定翻译上下文可用 `QCoreApplication::translate()`。QML 使用 `qsTr()`。动态内容通过 `%1` 等占位符插入。修改文案后运行以下命令，并用 Qt Linguist 补全 [relay_en.ts](../i18n/relay_en.ts)。

```sh
cmake --build build-desktop --target update_translations
cmake --build --preset desktop
ctest --preset desktop -R '^translations$'
```

发布时只编译已完成的条目。测试重新扫描整个 `src/`，从可执行文件内的资源逐条查找英文译文并比对占位符。新增语言时，在顶层 CMake 翻译目标中加入相应 TS，并更新 `src/app/language.cpp`、设置页的语言选项、启动帮助及翻译测试。

## 部署

Linux 的 `cmake --install build-desktop --prefix /path/to/prefix` 会安装程序、字体许可、桌面入口和 SVG 图标，需要主机已安装 Qt 运行时，且 `bin` 位于 PATH 中。需要可移动目录时，请使用 [Linux 离线包脚本](packaging.md)。

Windows 可用对应 Qt SDK 的 `windeployqt --qmldir src/ui build-desktop/relay.exe`。macOS 可用 `macdeployqt build-desktop/relay.app -qmldir=src/ui`。分发前请在目标机核对 SQLite、SVG、翻译、输入法、可选渲染库、插件依赖与许可，并完成所需的签名流程。
