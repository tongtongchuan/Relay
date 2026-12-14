# Relay

Relay 是本地运行的多智能体编程工作台。打开一个项目，在多个标签里并行使用 Codex、Pi 或 ACP 程序，边看对话边审查代码。桌面端由 C++20 和 Qt Quick 实现，无需浏览器或 Qt WebEngine。

[English](../README.md) · [智能体配置](agents.md) · [构建和测试](build.md) · [Linux 打包](packaging.md) · [项目结构](architecture.md)

![Relay 中文工作台，左侧是工作区，中间是对话和工具活动，右侧是变更树](preview.png)

## 第一次使用

Linux 解压包中的 `Relay` 可以直接运行。请保留整个解压目录。

```sh
./Relay-Linux-x86_64/Relay --demo --language zh_CN
```

1. 在演示项目中，点右侧文件查看逐行差异。发送「运行测试」体验一次审批，发送「查看代码」查看带高亮的代码。演示项目里的操作使用预置事件。
2. 要处理真实代码，先在终端安装、登录所需的 CLI。用左下角「添加项目」选择可信目录，或直接把目录作为启动参数传入。
3. 打开「设置」，确认各个程序都能找到。默认从 `PATH` 查找 `codex`、`pi` 和 `acp-agent`。例如使用 OpenCode 时，把 ACP 的程序设为其可执行文件的完整路径，启动参数填 `acp`。
4. 点击顶部的 `+` 添加智能体标签。输入 `@` 搜索项目文件，输入 `/` 查看工作台命令。文件引用以相对路径插入提示词。各标签独立保存模型、权限、草稿和会话 ID。
5. 切换标签时任务会继续运行。左侧工作区按状态或项目分组，等待审批的标签会显示提示。通过「历史记录」搜索消息、跳到匹配位置、重开已关闭标签或恢复归档工作区。

界面语言默认跟随系统，支持简体中文与 English。在「设置 → 界面语言」里切换后立即生效。日常模式记住偏好。真实消息、命令输出、项目名和手动修改过的标题保留原文。

## 代码审查和并行开发

![在本地 Git 仓库审查包含中文和空格的文件](review.png)

- 右栏可切换文件、未提交变更、已暂存、未暂存和会话变更。点文件打开预览，点文件行末的图标暂存或取消暂存。底部的提交历史可查看最近 80 次提交。
- 在 Git 根目录点击「提交」，确认暂存清单后使用本机 OpenPGP 密钥签名。请先在终端配置 Git 身份、GPG 和可用的签名密钥。签名失败时提交也会失败。
- 同一工作区的标签共享目录。两个智能体需要独立改代码时，在分支菜单中创建 Git 工作树。比如在 `atlas` 中创建 `topic/search` 分支，Relay 会在同级目录打开 `atlas-topic-search`，并为其创建独立工作区。归档不会删除 Git 文件或分支。
- 命令标签在当前目录运行单个非交互程序，例如 `git status`。含空格的参数用双引号包裹。输入框不展开管道、环境变量或重定向。命令直接使用本机权限。

## 启动选项

```sh
relay /path/to/project
relay --demo --language en
relay --snapshot preview.png --size 1400x900 --language zh_CN
relay --help
```

日常模式首次打开带有标识的演示项目。打开本地目录后，侧栏和历史搜索会切换到本地项目。再次启动会激活已有窗口并转交项目目录。`--language` 支持 `system`、`zh_CN` 和 `en`。`--size` 以逻辑像素指定本次窗口大小。

`--demo` 使用内存数据库和临时设置。**在其中打开真实目录后，操作会作用于本地文件**，退出时本次 Relay 历史不保留。`--snapshot` 只使用演示数据，保存截图后退出。

## 快捷键

macOS 使用 Command 对应表中的 Ctrl。

| 操作 | 按键 |
| --- | --- |
| 打开项目、新建工作区 | Ctrl + O、Ctrl + N |
| 同类智能体新标签、关闭标签 | Ctrl + T、Ctrl + W |
| 下一个、上一个智能体标签 | Ctrl + Tab、Ctrl + Shift + Tab |
| 搜索历史、聚焦输入框 | Ctrl + K、Ctrl + L |
| 发送、换行 | Enter、Shift + Enter |
| 显示或收起左栏、右栏 | Ctrl + B、Ctrl + Shift + D |
| 运行命令、刷新文件和变更 | Ctrl + 反引号、F5 |
| 设置、快捷键帮助 | Ctrl + 逗号、Ctrl + / |
| 关闭浮层、退出预览或中断当前任务 | Esc |

## 数据和权限

Relay 把项目路径、历史、草稿、工具输出和最近的会话差异明文保存在 Qt 本地应用数据目录的 `workspace.sqlite`。Linux 默认路径为 `~/.local/share/Relay/Relay/workspace.sqlite`。窗口布局、语言和 CLI 路径由 QSettings 保存。升级会在事务中迁移旧版数据。备份前先退出 Relay，另行保留各 CLI 的会话目录。

智能体由本地程序启动，所选程序可能把提示词、项目内容或工具结果发送给配置的模型服务。Codex 默认请求只读沙箱与人工审批。Pi 的只读选项限制可用工具，仍可访问项目以外的数据。ACP 由外部程序管理权限，需要明确授权。详细行为见[智能体配置](agents.md)。

## 从源码运行

准备 Qt 6.8 以上版本、CMake 3.22 以上版本、Ninja 和 C++20 编译器。运行完整测试还需要 Git。各系统依赖和启动路径见[构建说明](build.md)。

```sh
cmake --preset desktop
cmake --build --preset desktop --parallel 4
ctest --preset desktop
./build-desktop/relay --demo
```

Linux、Windows 和 macOS 共用 Qt Quick Controls Basic、主题、字体、布局和翻译。窗口装饰、输入法与字体抗锯齿由平台处理。本次验证覆盖 Linux，Windows 和 macOS 尚未实机测试。

布局和对话节奏参考 [Paseo](https://github.com/getpaseo/paseo)。内置 Inter、Noto Sans SC、JetBrains Mono 和 Lucide，字体及图标许可见 [assets/fonts](../assets/fonts)。
