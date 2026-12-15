# 在 Relay 中使用本地智能体

在终端安装并登录相应的 CLI，打开 Relay 设置，填入程序的绝对路径。留空时，Relay 从自身进程的 PATH 依次查找对应程序。桌面启动器继承的 PATH 可能与交互式终端不同。设置中的可用状态只检查本地入口，登录与模型访问由各 CLI 处理。

| 设置 | Codex | Pi | ACP |
| --- | --- | --- | --- |
| 默认程序名 | `codex` | `pi` | `acp-agent` |
| 启动方式 | `app-server --listen stdio://` | `--mode rpc` | 外部程序在标准输入输出上提供 ACP v1 服务 |
| 恢复依据 | Codex thread ID | Pi session ID | 需对端宣告支持 `session/resume` 或 `session/load` |
| 模型 | 由 Codex 解析 | CLI 模型表达式，可带供应商 | 仅能选择对端提供的模型 ID |
| 推理强度 | 传入 `turn/start` | 传入 `--thinking` | 使用对端默认值 |

在 Linux 和 macOS 上可使用带执行权限的 CLI，在 Windows 上可使用原生 `.exe`。三个系统都支持指定 `.js`、`.cjs` 或 `.mjs` 文件，需确保 PATH 中有 Node.js。对于 npm 安装的 CLI，可按安装包 `package.json` 的 `bin` 字段定位脚本。Relay 不运行 `.cmd` 包装器。

仅 ACP 接受额外启动参数。参数框按 Qt 的 `QProcess::splitCommand` 规则拆分，含空格的值用双引号括起。例如 `--acp --profile "work account"` 会传递三个参数。Relay 不通过 shell 展开变量、通配符或管道。不要在参数中写密钥，参数会保存到应用设置中。

## 权限边界

- **Codex** 默认请求只读沙箱，可切换为工作区可写。Relay 指定 `on-request` 与人工审批，并在发送提示前检查服务返回的目录和权限策略。沙箱内的操作可以直接执行。越过沙箱的命令、目录写入、网络与额外权限请求都需用户确认，请核对完整操作与授权时长。普通命令只允许一次，额外权限最多允许本轮，目录写入请求按卡片标出的会话范围生效。缺少操作详情的请求只允许拒绝。参见 [Codex App Server 文档](https://learn.chatgpt.com/docs/app-server)。
- **Pi** 的只读模式限制模型能用的工具，关闭扩展、技能、模板和需要信任的项目配置，只启用 `read,grep,find,ls`。Pi 仍可读取工作区外的文件并保存自身会话。启用写入后，Pi 会使用本地配置的工具和扩展，可能执行命令或修改工作区外文件。Pi 没有由 Relay 提供的系统级沙箱。Relay 转发扩展的确认对话框，取消无法显示的选择、输入和编辑请求。内置命令不保证触发确认。当前适配 Pi 1.10 的 RPC 和 `agent_settled` 事件，协议说明见安装包内的 `docs/rpc.md`、`docs/json.md` 与 `docs/rpc-extension-ui.md`。
- **ACP** 的文件、命令与联网权限由所选外部程序管理，必须在会话中明确同意后才会启动。Relay 不向该程序提供客户端文件读写或终端接口，也不额外挂载 MCP 服务。对于对端发起的[工具授权](https://agentclientprotocol.com/protocol/v1/tool-calls)，Relay 只选择一次性允许或拒绝，缺少单次允许选项时禁止批准。若工具没有提供有效输入，审批正文会保留完整的操作标题和相关路径。复制审批内容或查看已保存的决定时也能读到这些信息。程序自行执行的操作可能不会经过 Relay。
- 三种程序都以当前用户身份在选中的工作区目录中运行，并继承本机环境。请只配置可信程序，了解服务商对提示词、文件和工具输出的处理方式。

## 会话变更

Codex 提供整轮补丁。Pi 的 `edit` 工具在成功时可返回 `result.details.patch`，ACP 工具在完成时可提供带路径、旧文本和新文本的 `diff` 内容。Relay 在工作区内按文件归并这些操作，按顺序预览同一文件的多次编辑。Pi 的路径会按工具约定去掉开头的 `@`、展开 `~/`，ACP 的同名路径按字面处理。在普通文件夹中也可以查看。工具只提供路径或执行失败时，Relay 保留工具日志。

Pi 和 ACP 的预览只使用工具返回的内容。ACP 中间有多处修改时，小范围差异会对齐相同的行，大范围差异按一次连续替换展示。这些记录反映工具执行过程，和 Git 的最终净变更可能不同。单个文件的预览最多读取 512 KiB 或 6000 行，整轮 Pi 或 ACP 补丁最多保留 4,194,304 个 UTF-16 单元。超过整轮限制时，对话中会显示提示。

## 续聊和故障排查

每轮独立启动一个进程。历史对话由 Relay 保存在本地，下一轮按程序返回的会话 ID 恢复模型上下文。不要删除 CLI 自己的会话数据。ACP 优先恢复会话，若仅支持加载，会忽略加载期间重放的旧消息以避免重复显示。对端不支持[恢复或加载](https://agentclientprotocol.com/protocol/v1/session-setup)时，需要新建会话。模型选项遵循 [ACP 配置协议](https://agentclientprotocol.com/protocol/v1/session-config-options)。

启动阶段最多等待 60 秒。主动停止时发送相应的中断请求，超时后结束子进程。标准输出仅接收 UTF-8 JSONL，单条消息上限 32 MiB。为避免把额外的敏感信息写入聊天记录，Relay 不收集子进程的标准错误输出。若进程意外退出，在相同目录的终端中检查 CLI 版本、参数和登录状态。不要把凭据或完整日志贴到公共问题中。

## 离线验证

构建并运行 `ctest --test-dir build -R agents --output-on-failure`。该测试使用临时 HOME、独立 Qt 模拟程序和合成数据，覆盖参数传递、会话恢复、流式回复、审批、中断及失败路径。测试不需要真实账号、模型或网络。
