# Relay

Relay 是本地运行的多智能体编程工作台。一个文件夹对应一个工作区，可以在其中开多个会话，并行使用 Codex、Pi 或 ACP 程序。桌面端由 C++20 和 Qt Quick 实现，无需浏览器或 Qt WebEngine。

[English](../README.md) · [智能体配置](agents.md) · [构建和测试](build.md) · [Linux 打包](packaging.md) · [项目结构](architecture.md)

![在本地 Git 仓库审查包含中文和空格的文件](review.png)

## 第一次使用

Linux 解压包中的 `Relay` 可以直接运行。请保留整个解压目录。

```sh
./Relay-Linux-x86_64/Relay --language zh_CN
```

1. 在终端安装并登录所需的 CLI。
2. 在欢迎页点击「打开文件夹」选择可信目录，或直接把目录作为启动参数传入。点击左下角的「打开文件夹」可以添加其他工作区。再次打开同一目录会回到该工作区上次选中的会话。
3. 打开「设置」，确认各个程序都能找到。默认从 `PATH` 查找 `codex`、`pi` 和 `acp-agent`。例如使用 OpenCode 时，把 ACP 的程序设为其可执行文件的完整路径，启动参数填 `acp`。
4. 在侧栏展开文件夹，点击会话即可切换。「新建会话」沿用当前智能体。点击任意文件夹旁的 `+`，可以选择在该工作区使用哪个智能体。每段会话独立保存对话、模型、权限和草稿。输入 `@` 引用文件，输入 `/` 查看工作台命令。
5. 点击会话标题旁的菜单，可以重命名、置顶、标记完成或归档当前会话。其他会话的任务会继续运行，等待审批时侧栏会显示提示。通过「历史记录」搜索消息、跳到匹配位置或恢复已归档的会话。

界面语言默认跟随系统，支持简体中文和英语。在「设置 → 界面语言」里切换后立即生效，重启后保留偏好。消息、输出、文件夹名和自定义标题保留原文。

## 代码审查和并行开发

- 右栏可切换文件、未提交变更、已暂存、未暂存和会话变更。点文件打开预览，点文件行末的图标暂存或取消暂存。底部的提交历史可查看最近 80 次提交。
- 在 Git 根目录点击「提交」，确认暂存清单后使用本机 OpenPGP 密钥签名。请先在终端配置 Git 身份、GPG 和可用的签名密钥。签名失败时提交也会失败。
- 同一工作区的会话共享文件和 Git 状态。两个智能体需要独立改代码时，在分支菜单中创建 Git 工作树。比如在 `atlas` 中创建 `topic/search` 分支，Relay 会在同级目录打开 `atlas-topic-search`，并为其创建独立工作区。归档会话不会删除 Git 文件或分支。

## 启动选项

```sh
relay /path/to/project
relay --language en
relay --snapshot preview.png --size 1400x900 --language zh_CN
relay --help
```

首次启动时显示欢迎页。之后启动会恢复上次选中的会话。若已有窗口，再次启动会激活该窗口并转交文件夹路径。`--language` 支持 `system`、`zh_CN` 和 `en`。`--size` 以逻辑像素指定本次窗口大小。

`--snapshot` 使用独立的内存数据库，将欢迎页保存为 PNG 图片后退出，不读取本地工作区和历史记录。

## 快捷键

macOS 使用 Command 对应表中的 Ctrl。

| 操作 | 按键 |
| --- | --- |
| 打开文件夹 | Ctrl + O |
| 用当前智能体新建会话 | Ctrl + N 或 Ctrl + T |
| 关闭预览，或在当前工作区有多个会话时归档当前会话 | Ctrl + W |
| 当前工作区的下一个、上一个会话 | Ctrl + Tab、Ctrl + Shift + Tab |
| 搜索历史、聚焦输入框 | Ctrl + K、Ctrl + L |
| 发送、换行 | Enter、Shift + Enter |
| 显示或收起左栏、右栏 | Ctrl + B、Ctrl + Shift + D |
| 刷新文件和变更 | F5 |
| 设置、快捷键帮助 | Ctrl + 逗号、Ctrl + / |
| 关闭浮层、退出预览或中断当前任务 | Esc |

## 数据和权限

Relay 把工作区路径、历史、草稿、工具输出和最近的会话差异明文保存在 Qt 本地应用数据目录的 `workspace.sqlite`。Linux 默认路径为 `~/.local/share/Relay/Relay/workspace.sqlite`。窗口布局、语言和 CLI 路径由 QSettings 保存。请另行保留各 CLI 的会话目录，以便恢复上下文。

智能体由本地程序启动，所选程序可能把提示词、项目内容或工具结果发送给配置的模型服务。Codex 默认请求只读沙箱与人工审批。Pi 的只读选项限制可用工具，仍可访问工作区以外的数据。ACP 由外部程序管理权限，需要明确授权。详细行为见[智能体配置](agents.md)。

### 从旧版升级

如果发现不兼容的旧数据库，Relay 会在启动时退出，保留原有数据，不会自动迁移。请退出所有 Relay 实例，备份整个 Relay 数据目录，再把 `workspace.sqlite` 和同目录下的配套文件（如 `workspace.sqlite-wal`、`workspace.sqlite-shm`、`workspace.sqlite-journal`）一起移到其他目录。重新启动 Relay 后会创建空数据库。如需查看历史记录，请在独立的用户环境中用旧版 Relay 打开备份的副本。

## 从源码运行

准备 Qt 6.8 以上版本、CMake 3.22 以上版本、Ninja 和 C++20 编译器。运行完整测试还需要 Git。各系统依赖和启动路径见[构建说明](build.md)。

```sh
cmake --preset desktop
cmake --build --preset desktop --parallel 4
ctest --preset desktop
./build-desktop/relay
```

Linux、Windows 和 macOS 共用 Qt Quick Controls Basic、主题、字体、布局和翻译。窗口装饰、输入法与字体抗锯齿由平台处理。本次验证覆盖 Linux，Windows 和 macOS 尚未实机测试。

布局和对话节奏参考 [Paseo](https://github.com/getpaseo/paseo)。内置 Inter、Noto Sans SC、JetBrains Mono 和 Lucide，字体及图标许可见 [assets/fonts](../assets/fonts)。
