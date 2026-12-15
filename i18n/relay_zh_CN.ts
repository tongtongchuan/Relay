<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE TS>
<TS version="2.1" language="zh_CN" sourcelanguage="en">
<context>
    <name>Acp</name>
    <message>
        <source>The external ACP program manages file access. Only enable write access if you trust this program.</source>
        <translation>ACP 的文件权限由外部程序管理。请确认信任该程序并允许写入后再运行。</translation>
    </message>
    <message>
        <source>ACP does not support reasoning effort. Choose Auto.</source>
        <translation>ACP 暂不支持设置推理强度，请选择默认值。</translation>
    </message>
    <message>
        <source>This ACP program does not support protocol version 1.</source>
        <translation>ACP 程序不支持协议版本 1。</translation>
    </message>
    <message>
        <source>This ACP program cannot resume sessions. Start a new session.</source>
        <translation>该 ACP 程序不支持恢复历史会话，请新建会话。</translation>
    </message>
    <message>
        <source>ACP returned a different session ID.</source>
        <translation>ACP 未返回匹配的会话 ID。</translation>
    </message>
    <message>
        <source>The ACP program did not confirm the selected model.</source>
        <translation>ACP 程序未确认切换到所选模型。</translation>
    </message>
    <message>
        <source>The ACP reply reached the length limit.</source>
        <translation>ACP 回复已达到长度上限。</translation>
    </message>
    <message>
        <source>ACP reached the tool call limit for this turn.</source>
        <translation>ACP 已达到本轮调用上限。</translation>
    </message>
    <message>
        <source>The ACP program declined this request.</source>
        <translation>ACP 程序拒绝了本轮请求。</translation>
    </message>
    <message>
        <source>ACP reported an unknown stop reason (%1).</source>
        <translation>ACP 返回了未知的停止原因（%1）。</translation>
    </message>
    <message>
        <source>This ACP program does not offer %1. Choose the default model or an available model.</source>
        <translation>该 ACP 程序未提供模型 %1，请选择默认值或可用模型。</translation>
    </message>
    <message>
        <source>Plan</source>
        <translation>工作计划</translation>
    </message>
    <message>
        <source>Tool call</source>
        <translation>调用工具</translation>
    </message>
    <message>
        <source>This request cannot be approved because the operation details are missing.</source>
        <translation>缺少操作详情，无法批准此请求。</translation>
    </message>
    <message>
        <source>This program does not offer one-time approval.</source>
        <translation>该程序未提供单次授权选项。</translation>
    </message>
    <message>
        <source>Allow tool call?</source>
        <translation>请求调用工具</translation>
    </message>
    <message>
        <source>Allow once</source>
        <translation>允许一次</translation>
    </message>
</context>
<context>
    <name>AgentRegistry</name>
    <message>
        <source>Unknown agent %1.</source>
        <translation>未知的智能体 %1。</translation>
    </message>
    <message>
        <source>Could not find %1. Install the CLI or enter its full path in Settings.</source>
        <translation>找不到 %1。请安装对应的 CLI，或在设置中指定完整路径。</translation>
    </message>
    <message>
        <source>Could not start %1. Enter the full path to the executable in Settings.</source>
        <translation>无法启动 %1。请在设置中指定可执行文件的完整路径。</translation>
    </message>
    <message>
        <source>To run the %1 script, add Node.js to PATH.</source>
        <translation>运行 %1 的脚本需要 PATH 中的 Node.js。</translation>
    </message>
    <message>
        <source>Select the %1 .exe file or JavaScript entry point.</source>
        <translation>请指定 %1 的 .exe 文件或 JavaScript 入口脚本。</translation>
    </message>
    <message>
        <source>Only ACP supports custom launch arguments.</source>
        <translation>只有 ACP 支持自定义启动参数。</translation>
    </message>
    <message>
        <source>Check for unmatched double quotes or invalid characters in the ACP arguments.</source>
        <translation>请检查 ACP 参数中的双引号或无效字符。</translation>
    </message>
</context>
<context>
    <name>ApprovalCard</name>
    <message>
        <source>Needs approval</source>
        <translation>等待审批</translation>
    </message>
    <message>
        <source>Copy request</source>
        <translation>复制审批内容</translation>
    </message>
    <message>
        <source>Deny</source>
        <translation>拒绝</translation>
    </message>
    <message>
        <source>Allow once</source>
        <translation>允许一次</translation>
    </message>
</context>
<context>
    <name>Chat</name>
    <message>
        <source>Load earlier messages</source>
        <translation>加载更早的消息</translation>
    </message>
    <message>
        <source>Load newer messages</source>
        <translation>加载后续消息</translation>
    </message>
    <message>
        <source>Waiting to save the conversation…</source>
        <translation>等待保存会话…</translation>
    </message>
    <message>
        <source>Stopping…</source>
        <translation>正在停止…</translation>
    </message>
    <message>
        <source>%1 is working…</source>
        <translation>%1 正在工作…</translation>
    </message>
    <message>
        <source>Start a conversation with %1</source>
        <translation>与 %1 开始对话</translation>
    </message>
    <message>
        <source>Jump to latest</source>
        <translation>回到最新消息</translation>
    </message>
    <message>
        <source>%1 agents</source>
        <translation>%1 个智能体</translation>
    </message>
    <message>
        <source>%1 · %2</source>
        <translation>%1 · %2</translation>
    </message>
    <message>
        <source>Needs approval</source>
        <translation>等待审批</translation>
    </message>
    <message>
        <source>Running</source>
        <translation>运行中</translation>
    </message>
</context>
<context>
    <name>Codex</name>
    <message>
        <source>Codex returned a different thread ID.</source>
        <translation>Codex 未返回匹配的会话 ID。</translation>
    </message>
    <message>
        <source>Codex did not apply the selected sandbox or manual approval policy. Check your CLI configuration.</source>
        <translation>Codex 未应用所选的沙箱或人工审批策略。请检查 CLI 配置。</translation>
    </message>
    <message>
        <source>The working directory returned by Codex does not match this project.</source>
        <translation>Codex 返回的工作目录与当前项目不一致。</translation>
    </message>
    <message>
        <source>Codex returned a different turn ID.</source>
        <translation>Codex 未返回匹配的轮次 ID。</translation>
    </message>
    <message>
        <source>This turn failed.</source>
        <translation>本轮请求失败。</translation>
    </message>
    <message>
        <source>Codex request failed.</source>
        <translation>Codex 请求失败。</translation>
    </message>
    <message>
        <source>%1 files</source>
        <translation>%1 个文件</translation>
    </message>
    <message>
        <source>Search</source>
        <translation>搜索</translation>
    </message>
    <message>
        <source>Tool call</source>
        <translation>调用工具</translation>
    </message>
    <message>
        <source>Plan</source>
        <translation>工作计划</translation>
    </message>
    <message>
        <source>Allow command?</source>
        <translation>请求运行命令</translation>
    </message>
    <message>
        <source>Allow file changes?</source>
        <translation>请求修改文件</translation>
    </message>
    <message>
        <source>Allow once</source>
        <translation>允许一次</translation>
    </message>
    <message>
        <source>Grant additional permissions for this turn?</source>
        <translation>请求本轮额外权限</translation>
    </message>
    <message>
        <source>Allow for this turn</source>
        <translation>本轮允许</translation>
    </message>
    <message>
        <source>Allow directory writes for this session?</source>
        <translation>请求本会话的目录写入权限</translation>
    </message>
    <message>
        <source>Allow for this session</source>
        <translation>本会话允许</translation>
    </message>
    <message>
        <source>Allow network access?</source>
        <translation>请求网络访问</translation>
    </message>
    <message>
        <source>Allow terminal input?</source>
        <translation>请求向终端发送输入</translation>
    </message>
    <message>
        <source>This request cannot be approved because the operation details are missing.</source>
        <translation>缺少操作详情，无法批准此请求。</translation>
    </message>
</context>
<context>
    <name>Command</name>
    <message>
        <source>Could not start the command. %1</source>
        <translation>无法启动命令。%1</translation>
    </message>
    <message>
        <source>Open a local project first.</source>
        <translation>请先打开本地项目。</translation>
    </message>
    <message>
        <source>Check the command for unmatched quotes or line breaks.</source>
        <translation>请检查命令中的双引号和换行。</translation>
    </message>
    <message>
        <source>Could not find the program. Check the name or enter its full path.</source>
        <translation>找不到程序，请检查名称或输入完整路径。</translation>
    </message>
</context>
<context>
    <name>CommandPane</name>
    <message>
        <source>Copy output</source>
        <translation>复制输出</translation>
    </message>
    <message>
        <source>Clear command and output</source>
        <translation>清空命令与输出</translation>
    </message>
    <message>
        <source>Run a local program directly in this directory without a shell. Use double quotes around arguments that contain spaces.</source>
        <translation>直接在此目录运行本地程序，不经过 Shell。参数含空格时用双引号括起。</translation>
    </message>
    <message>
        <source>Stop</source>
        <translation>停止</translation>
    </message>
    <message>
        <source>Run</source>
        <translation>运行</translation>
    </message>
    <message>
        <source>Ready</source>
        <translation>等待命令</translation>
    </message>
    <message>
        <source>Running</source>
        <translation>运行中</translation>
    </message>
    <message>
        <source>Stopping…</source>
        <translation>正在停止…</translation>
    </message>
    <message>
        <source>Stopped</source>
        <translation>已停止</translation>
    </message>
    <message>
        <source>Failed</source>
        <translation>运行失败</translation>
    </message>
    <message>
        <source>Exit code %1</source>
        <translation>退出码 %1</translation>
    </message>
</context>
<context>
    <name>Composer</name>
    <message>
        <source>Workspace write</source>
        <translation>项目可写</translation>
    </message>
    <message>
        <source>Allow writes</source>
        <translation>允许写入</translation>
    </message>
    <message>
        <source>Managed by ACP</source>
        <translation>由 ACP 管理</translation>
    </message>
    <message>
        <source>Access off</source>
        <translation>尚未授权</translation>
    </message>
    <message>
        <source>Read only</source>
        <translation>只读</translation>
    </message>
    <message>
        <source>Auto</source>
        <translation>自动</translation>
    </message>
    <message>
        <source>Low</source>
        <translation>低</translation>
    </message>
    <message>
        <source>Medium</source>
        <translation>中</translation>
    </message>
    <message>
        <source>High</source>
        <translation>高</translation>
    </message>
    <message>
        <source>New workspace</source>
        <translation>新建工作区</translation>
    </message>
    <message>
        <source>History</source>
        <translation>历史记录</translation>
    </message>
    <message>
        <source>Files and changes</source>
        <translation>查看文件和变更</translation>
    </message>
    <message>
        <source>Set model</source>
        <translation>设置模型</translation>
    </message>
    <message>
        <source>Open settings</source>
        <translation>打开设置</translation>
    </message>
    <message>
        <source>Respond to the approval request first.</source>
        <translation>请先处理审批请求。</translation>
    </message>
    <message>
        <source>Disable ACP</source>
        <translation>停用 ACP</translation>
    </message>
    <message>
        <source>Reference a file</source>
        <translation>引用文件</translation>
    </message>
    <message>
        <source>Quick commands</source>
        <translation>快捷命令</translation>
    </message>
    <message>
        <source>Add agent</source>
        <translation>添加智能体</translation>
    </message>
    <message>
        <source>Message %1…</source>
        <translation>发送消息给 %1…</translation>
    </message>
    <message>
        <source>Message %1, tag @files, or use /commands</source>
        <translation>发送消息给 %1，用 @ 引用文件或 / 使用快捷命令</translation>
    </message>
    <message>
        <source>Message</source>
        <translation>输入消息</translation>
    </message>
    <message>
        <source>Add context</source>
        <translation>添加上下文</translation>
    </message>
    <message>
        <source>Default model</source>
        <translation>默认模型</translation>
    </message>
    <message>
        <source>Reasoning effort</source>
        <translation>推理强度</translation>
    </message>
    <message>
        <source>Stop generating  %1</source>
        <translation>停止生成  %1</translation>
    </message>
    <message>
        <source>Send  %1</source>
        <translation>发送  %1</translation>
    </message>
</context>
<context>
    <name>Conversations</name>
    <message>
        <source>Generation stopped</source>
        <translation>已停止生成</translation>
    </message>
    <message>
        <source>Request approved</source>
        <translation>已允许请求</translation>
    </message>
    <message>
        <source>Request denied</source>
        <translation>已拒绝请求</translation>
    </message>
</context>
<context>
    <name>GitForm</name>
    <message>
        <source>Staged files · %1</source>
        <translation>已暂存 %1 个文件</translation>
    </message>
    <message>
        <source>Only staged changes will be committed. Review the files and check your local GPG signing key.</source>
        <translation>仅提交暂存区内容，使用本机 GPG 密钥签名。请确认暂存文件与签名配置。</translation>
    </message>
    <message>
        <source>No files are staged. Use the icon next to a file under Changes to stage it.</source>
        <translation>暂无已暂存的文件。点击变更列表中文件右侧的图标进行暂存。</translation>
    </message>
    <message>
        <source>Choose a local branch that is not checked out, or enter a new branch name. Relay creates a worktree beside the repository and opens it in a new workspace.</source>
        <translation>选择未被占用的本地分支，或输入新分支名。Relay 会在仓库旁创建独立工作树并打开新工作区。</translation>
    </message>
    <message>
        <source>Commit message</source>
        <translation>提交说明</translation>
    </message>
    <message>
        <source>Branch name</source>
        <translation>分支名</translation>
    </message>
    <message>
        <source>Choose a local branch</source>
        <translation>选择本地分支</translation>
    </message>
    <message>
        <source>Working…</source>
        <translation>正在处理，请稍候…</translation>
    </message>
    <message>
        <source>Staged changes or the commit target changed. Close this dialog and review again.</source>
        <translation>暂存内容或提交目标已更改。请关闭窗口并重新确认。</translation>
    </message>
    <message>
        <source>Close</source>
        <translation>关闭</translation>
    </message>
    <message>
        <source>Sign and commit</source>
        <translation>签名并提交</translation>
    </message>
    <message>
        <source>Create worktree</source>
        <translation>检出到工作树</translation>
    </message>
    <message>
        <source>Create branch and worktree</source>
        <translation>创建分支和工作树</translation>
    </message>
</context>
<context>
    <name>HistoryPage</name>
    <message>
        <source>Search workspaces, agents, or messages</source>
        <translation>搜索工作区、智能体或消息正文</translation>
    </message>
    <message>
        <source>No matching sessions</source>
        <translation>没有匹配的会话</translation>
    </message>
    <message>
        <source>Searching…</source>
        <translation>搜索中…</translation>
    </message>
    <message>
        <source>Archived</source>
        <translation>已归档</translation>
    </message>
    <message>
        <source>Closed</source>
        <translation>已关闭</translation>
    </message>
    <message>
        <source>Select a closed tab or archived workspace to restore it.</source>
        <translation>选中已归档的工作区或已关闭的标签即可恢复。</translation>
    </message>
</context>
<context>
    <name>Inspector</name>
    <message>
        <source>Binary file</source>
        <translation>二进制文件</translation>
    </message>
    <message>
        <source>+%1  −%2</source>
        <translation>+%1  −%2</translation>
    </message>
    <message>
        <source>%1 / %2</source>
        <translation>%1 / %2</translation>
    </message>
    <message>
        <source>Select a file in this commit</source>
        <translation>选择提交中的文件</translation>
    </message>
    <message>
        <source>Reference in message</source>
        <translation>引用到消息</translation>
    </message>
    <message>
        <source>Wrap lines</source>
        <translation>自动换行</translation>
    </message>
    <message>
        <source>Toggle raw text</source>
        <translation>切换原文</translation>
    </message>
    <message>
        <source>Copy raw text</source>
        <translation>复制原文</translation>
    </message>
    <message>
        <source>Close preview</source>
        <translation>关闭预览</translation>
    </message>
    <message>
        <source>This file is large. Only the first part is shown.</source>
        <translation>文件较大，仅显示开头部分。</translation>
    </message>
    <message>
        <source>Loading…</source>
        <translation>读取中…</translation>
    </message>
    <message>
        <source>Binary files cannot be previewed as text.</source>
        <translation>二进制文件无法以文本预览。</translation>
    </message>
    <message>
        <source>Empty file</source>
        <translation>空文件</translation>
    </message>
    <message>
        <source>No line changes to show.</source>
        <translation>没有可显示的行变更。</translation>
    </message>
</context>
<context>
    <name>JsonRpcAgent</name>
    <message>
        <source>This ACP program requires authentication. Sign in to the program in your terminal and retry.</source>
        <translation>ACP 程序需要认证。请在终端登录该程序后重试。</translation>
    </message>
    <message>
        <source>Request failed</source>
        <translation>请求失败</translation>
    </message>
    <message>
        <source>%1 · %2</source>
        <translation>%1 · %2</translation>
    </message>
    <message>
        <source>Unsupported request</source>
        <translation>未支持的请求</translation>
    </message>
</context>
<context>
    <name>Main</name>
    <message>
        <source>%1 — Relay</source>
        <translation>%1 — Relay</translation>
    </message>
    <message>
        <source>Local program found</source>
        <translation>已找到本地程序</translation>
    </message>
    <message>
        <source>Configure in Settings</source>
        <translation>需在设置中配置</translation>
    </message>
    <message>
        <source>Open command panel</source>
        <translation>打开命令面板</translation>
    </message>
    <message>
        <source>Wait for the current Git operation to finish.</source>
        <translation>请等待当前 Git 操作完成。</translation>
    </message>
    <message>
        <source>Relay will quit when tasks have stopped and conversations are saved.</source>
        <translation>正在停止任务并保存会话，完成后将自动退出。</translation>
    </message>
    <message>
        <source>Add local project</source>
        <translation>添加本地项目</translation>
    </message>
    <message>
        <source>Add project</source>
        <translation>添加项目</translation>
    </message>
    <message>
        <source>Settings</source>
        <translation>设置</translation>
    </message>
    <message>
        <source>Keyboard shortcuts</source>
        <translation>键盘快捷键</translation>
    </message>
    <message>
        <source>New workspace</source>
        <translation>新建工作区</translation>
    </message>
    <message>
        <source>History</source>
        <translation>历史记录</translation>
    </message>
    <message>
        <source>New tab with the same agent</source>
        <translation>新建同类智能体标签</translation>
    </message>
    <message>
        <source>Next tab</source>
        <translation>下一个标签</translation>
    </message>
    <message>
        <source>Previous tab</source>
        <translation>上一个标签</translation>
    </message>
    <message>
        <source>Close preview</source>
        <translation>关闭预览</translation>
    </message>
    <message>
        <source>Close command panel</source>
        <translation>关闭命令面板</translation>
    </message>
    <message>
        <source>Close tab</source>
        <translation>关闭标签</translation>
    </message>
    <message>
        <source>Toggle sidebar</source>
        <translation>切换侧栏</translation>
    </message>
    <message>
        <source>Toggle file panel</source>
        <translation>切换文件面板</translation>
    </message>
    <message>
        <source>Focus message box</source>
        <translation>聚焦输入框</translation>
    </message>
    <message>
        <source>Refresh files and changes</source>
        <translation>刷新文件和变更</translation>
    </message>
    <message>
        <source>Dismiss panel or stop generation</source>
        <translation>关闭面板或停止生成</translation>
    </message>
</context>
<context>
    <name>MessageItem</name>
    <message>
        <source>Copy message · %1</source>
        <translation>复制消息 · %1</translation>
    </message>
    <message>
        <source>Edit</source>
        <translation>编辑</translation>
    </message>
    <message>
        <source>Read</source>
        <translation>读取</translation>
    </message>
    <message>
        <source>Shell</source>
        <translation>终端</translation>
    </message>
    <message>
        <source>Search</source>
        <translation>搜索</translation>
    </message>
    <message>
        <source>Tool</source>
        <translation>工具</translation>
    </message>
</context>
<context>
    <name>PagedOutput</name>
    <message>
        <source>Plain text  ·  %1</source>
        <translation>纯文本  ·  %1</translation>
    </message>
    <message>
        <source>Previous page</source>
        <translation>上一页</translation>
    </message>
    <message>
        <source>%1 / %2</source>
        <translation>%1 / %2</translation>
    </message>
    <message>
        <source>Next page</source>
        <translation>下一页</translation>
    </message>
    <message>
        <source>Copy full text</source>
        <translation>复制全文</translation>
    </message>
</context>
<context>
    <name>Pi</name>
    <message>
        <source>Invalid Pi session ID. Start a new session.</source>
        <translation>Pi 会话 ID 无效，请新建会话。</translation>
    </message>
    <message>
        <source>Check the Pi model and reasoning effort.</source>
        <translation>请检查 Pi 的模型和推理强度设置。</translation>
    </message>
    <message>
        <source>Pi request failed.</source>
        <translation>Pi 请求失败。</translation>
    </message>
    <message>
        <source>Pi returned a different session ID.</source>
        <translation>Pi 未返回匹配的会话 ID。</translation>
    </message>
    <message>
        <source>Pi could not find an available model. Sign in and configure a model in the Pi CLI.</source>
        <translation>Pi 未找到可用模型。请先在 Pi CLI 中登录并配置模型。</translation>
    </message>
    <message>
        <source>The Pi reply reached the length limit.</source>
        <translation>Pi 回复已达到长度上限。</translation>
    </message>
    <message>
        <source>Pi is retrying</source>
        <translation>Pi 正在重试</translation>
    </message>
    <message>
        <source>Pi could not complete the retry.</source>
        <translation>Pi 重试失败。</translation>
    </message>
    <message>
        <source>Pi retried</source>
        <translation>Pi 已重试</translation>
    </message>
    <message>
        <source>Pi extension notification</source>
        <translation>Pi 扩展通知</translation>
    </message>
    <message>
        <source>Pi extension request cancelled</source>
        <translation>已取消 Pi 扩展请求</translation>
    </message>
    <message>
        <source>Confirm Pi extension request</source>
        <translation>Pi 扩展请求确认</translation>
    </message>
    <message>
        <source>A Pi extension sent this request and controls what happens if you confirm.</source>
        <translation>由 Pi 扩展发起，确认后的行为由该扩展决定。</translation>
    </message>
    <message>
        <source>Confirm</source>
        <translation>确认</translation>
    </message>
</context>
<context>
    <name>QCommandLineParser</name>
    <message>
        <source>Displays help, including generic Qt options.</source>
        <translation>显示帮助，包括 Qt 通用选项。</translation>
    </message>
</context>
<context>
    <name>Relay</name>
    <message>
        <source>Save the welcome screen as a PNG and exit.</source>
        <translation>将欢迎页保存为 PNG 图片后退出。</translation>
    </message>
    <message>
        <source>Set the window size in logical pixels, for example 1280x800.</source>
        <translation>窗口逻辑像素尺寸，例如 1280x800。</translation>
    </message>
    <message>
        <source>Override the UI language (system, zh_CN or en).</source>
        <translation>指定界面语言（system、zh_CN 或 en）。</translation>
    </message>
    <message>
        <source>Open a local project.</source>
        <translation>打开本地项目。</translation>
    </message>
    <message>
        <source>Could not open the project folder “%1”.</source>
        <translation>无法打开项目文件夹“%1”。</translation>
    </message>
    <message>
        <source>Cannot create the data directory “%1”.</source>
        <translation>无法创建数据目录“%1”。</translation>
    </message>
    <message>
        <source>Cannot open the workspace. Check directory permissions or the existing Relay window.</source>
        <translation>无法访问工作区，请检查目录权限或已打开的 Relay 窗口。</translation>
    </message>
    <message>
        <source>Could not load font %1.</source>
        <translation>无法加载字体 %1。</translation>
    </message>
</context>
<context>
    <name>Repository</name>
    <message>
        <source>Project directory not found.</source>
        <translation>找不到项目目录。</translation>
    </message>
    <message>
        <source>Git not found. Check PATH.</source>
        <translation>未找到 Git，请检查 PATH。</translation>
    </message>
    <message>
        <source>Could not start Git. %1</source>
        <translation>无法启动 Git。%1</translation>
    </message>
    <message>
        <source>Git timed out. Refresh and try again.</source>
        <translation>Git 操作超时，请刷新后重试。</translation>
    </message>
    <message>
        <source>Git output is too large. Open a smaller project.</source>
        <translation>Git 输出过大，请缩小项目范围。</translation>
    </message>
    <message>
        <source>Git operation failed.</source>
        <translation>Git 操作失败。</translation>
    </message>
    <message>
        <source>Could not read the repository. Check the Git configuration and directory permissions.</source>
        <translation>无法读取仓库，请检查 Git 配置与目录权限。</translation>
    </message>
    <message>
        <source>The branch or HEAD has changed. Refresh and review the commit target again.</source>
        <translation>分支或 HEAD 已更改，请刷新并重新确认提交目标。</translation>
    </message>
    <message>
        <source>Only regular files within the project can be previewed.</source>
        <translation>只能预览项目内的普通文件。</translation>
    </message>
    <message>
        <source>A Git filename is not valid UTF-8. Changes cannot be read.</source>
        <translation>Git 文件名不是有效的 UTF-8，无法读取变更。</translation>
    </message>
    <message>
        <source>More than %1 files changed. Open a smaller project.</source>
        <translation>变更文件超过 %1 个，请缩小项目范围。</translation>
    </message>
    <message>
        <source>The file list shows up to %1 files, giving priority to changed files.</source>
        <translation>文件列表最多显示 %1 个文件，优先保留变更文件。</translation>
    </message>
    <message>
        <source>Cannot preview this path or commit.</source>
        <translation>无法预览此路径或提交。</translation>
    </message>
    <message>
        <source>Unsupported preview mode.</source>
        <translation>不支持此预览方式。</translation>
    </message>
    <message>
        <source>The repository changed. Refresh and try again.</source>
        <translation>仓库已更改，请刷新后重试。</translation>
    </message>
    <message>
        <source>Cannot verify Git HEAD. Refresh and try again.</source>
        <translation>无法确认 Git HEAD，请刷新后重试。</translation>
    </message>
    <message>
        <source>Invalid Git branch name.</source>
        <translation>无效的 Git 分支名称。</translation>
    </message>
    <message>
        <source>Choose another branch for the worktree. The target path is unavailable. %1</source>
        <translation>请为工作树选择其他分支，目标路径不可用。%1</translation>
    </message>
    <message>
        <source>Open the repository root to review all staged changes before committing.</source>
        <translation>请打开 Git 根目录后再提交，以确认全部暂存内容。</translation>
    </message>
    <message>
        <source>Enter a valid commit message.</source>
        <translation>请输入有效的提交说明。</translation>
    </message>
    <message>
        <source>The index is empty or has changed. Refresh and review the staged files before committing.</source>
        <translation>暂存区为空或已更改，请刷新并确认后再提交。</translation>
    </message>
    <message>
        <source>The file is no longer in Changes. Please refresh.</source>
        <translation>文件已不在变更列表中，请刷新。</translation>
    </message>
    <message>
        <source>Signed and committed the staged changes.</source>
        <translation>已签名并提交暂存的变更。</translation>
    </message>
    <message>
        <source>Git operation completed in the original project.</source>
        <translation>已完成原项目的 Git 操作。</translation>
    </message>
    <message>
        <source>Wait for the current Git operation to finish.</source>
        <translation>请等待当前 Git 操作完成。</translation>
    </message>
    <message>
        <source>This directory is not a Git worktree.</source>
        <translation>当前目录不是 Git 工作树。</translation>
    </message>
    <message>
        <source>Staged changes or the commit target changed. Close this dialog and review again.</source>
        <translation>暂存内容或提交目标已更改。请关闭窗口并重新确认。</translation>
    </message>
</context>
<context>
    <name>ReviewPane</name>
    <message>
        <source>Session changes</source>
        <translation>会话变更</translation>
    </message>
    <message>
        <source>Uncommitted</source>
        <translation>未提交</translation>
    </message>
    <message>
        <source>Staged</source>
        <translation>已暂存</translation>
    </message>
    <message>
        <source>Unstaged</source>
        <translation>未暂存</translation>
    </message>
    <message>
        <source>Filter files</source>
        <translation>筛选文件</translation>
    </message>
    <message>
        <source>Collapse all</source>
        <translation>全部折叠</translation>
    </message>
    <message>
        <source>Expand all</source>
        <translation>全部展开</translation>
    </message>
    <message>
        <source>New Git worktree</source>
        <translation>新建 Git 工作树</translation>
    </message>
    <message>
        <source>Files</source>
        <translation>文件</translation>
    </message>
    <message>
        <source>Changes</source>
        <translation>变更</translation>
    </message>
    <message>
        <source>Hide file panel</source>
        <translation>收起文件面板</translation>
    </message>
    <message>
        <source>Create worktree from branch</source>
        <translation>从分支新建工作树</translation>
    </message>
    <message>
        <source>Filter changes</source>
        <translation>筛选变更</translation>
    </message>
    <message>
        <source>Refresh workspace</source>
        <translation>刷新工作区</translation>
    </message>
    <message>
        <source>File options</source>
        <translation>文件选项</translation>
    </message>
    <message>
        <source>Filter paths</source>
        <translation>筛选路径</translation>
    </message>
    <message>
        <source>Clear filter</source>
        <translation>清除筛选</translation>
    </message>
    <message>
        <source>Only the first 30,000 changed files in this session are shown.</source>
        <translation>会话变更超过上限，仅显示前 30,000 个文件。</translation>
    </message>
    <message>
        <source>Reading project…</source>
        <translation>正在读取项目…</translation>
    </message>
    <message>
        <source>No matching files</source>
        <translation>没有匹配的文件</translation>
    </message>
    <message>
        <source>No changes</source>
        <translation>暂无变更</translation>
    </message>
    <message>
        <source>Empty folder</source>
        <translation>文件夹为空</translation>
    </message>
    <message>
        <source>Commits</source>
        <translation>提交历史</translation>
    </message>
    <message>
        <source>No commits yet</source>
        <translation>暂无提交</translation>
    </message>
</context>
<context>
    <name>SettingsPage</name>
    <message>
        <source>System</source>
        <translation>跟随系统</translation>
    </message>
    <message>
        <source>Simplified Chinese</source>
        <translation>简体中文</translation>
    </message>
    <message>
        <source>Select agent program</source>
        <translation>选择智能体程序</translation>
    </message>
    <message>
        <source>Language</source>
        <translation>界面语言</translation>
    </message>
    <message>
        <source>Local agents</source>
        <translation>本地智能体</translation>
    </message>
    <message>
        <source>Full path to executable or script</source>
        <translation>可执行文件或脚本的完整路径</translation>
    </message>
    <message>
        <source>Leave blank to find %1 on PATH</source>
        <translation>留空时从 PATH 查找 %1</translation>
    </message>
    <message>
        <source>Choose program</source>
        <translation>选择程序</translation>
    </message>
    <message>
        <source>Optional arguments, without secrets</source>
        <translation>启动参数（可选，请勿填写密钥）</translation>
    </message>
    <message>
        <source>Only the local program is checked. Sign in from a terminal. Saved paths take effect on your next turn.</source>
        <translation>仅检查本地程序。请在终端完成登录，保存的路径会从下一轮对话开始使用。</translation>
    </message>
    <message>
        <source>Relay  %1</source>
        <translation>Relay  %1</translation>
    </message>
    <message>
        <source>Close</source>
        <translation>关闭</translation>
    </message>
    <message>
        <source>Save settings</source>
        <translation>保存配置</translation>
    </message>
</context>
<context>
    <name>Sidebar</name>
    <message>
        <source>Add local project</source>
        <translation>添加本地项目</translation>
    </message>
    <message>
        <source>Pinned</source>
        <translation>已置顶</translation>
    </message>
    <message>
        <source>Workspaces</source>
        <translation>工作区</translation>
    </message>
    <message>
        <source>Needs approval</source>
        <translation>等待审批</translation>
    </message>
    <message>
        <source>Ready to review</source>
        <translation>待审查</translation>
    </message>
    <message>
        <source>In progress</source>
        <translation>进行中</translation>
    </message>
    <message>
        <source>Done</source>
        <translation>已完成</translation>
    </message>
    <message>
        <source>No matching workspaces</source>
        <translation>没有匹配的工作区</translation>
    </message>
    <message>
        <source>Hide sidebar  %1</source>
        <translation>收起侧栏  %1</translation>
    </message>
    <message>
        <source>New workspace</source>
        <translation>新建工作区</translation>
    </message>
    <message>
        <source>History</source>
        <translation>历史记录</translation>
    </message>
    <message>
        <source>Projects</source>
        <translation>项目</translation>
    </message>
    <message>
        <source>Filter workspaces</source>
        <translation>筛选工作区</translation>
    </message>
    <message>
        <source>Clear filter</source>
        <translation>清除筛选</translation>
    </message>
    <message>
        <source>Group workspaces</source>
        <translation>工作区分组</translation>
    </message>
    <message>
        <source>Group by status</source>
        <translation>按状态分组</translation>
    </message>
    <message>
        <source>Group by project</source>
        <translation>按项目分组</translation>
    </message>
    <message>
        <source>Add project</source>
        <translation>添加项目</translation>
    </message>
    <message>
        <source>Shortcuts</source>
        <translation>快捷键</translation>
    </message>
    <message>
        <source>Settings</source>
        <translation>设置</translation>
    </message>
</context>
<context>
    <name>StartupError</name>
    <message>
        <source>Relay could not start</source>
        <translation>Relay 无法启动</translation>
    </message>
    <message>
        <source>Close</source>
        <translation>关闭</translation>
    </message>
</context>
<context>
    <name>StdioAgent</name>
    <message>
        <source>%1 timed out. Check the CLI sign-in and project configuration.</source>
        <translation>等待 %1 响应超时，请检查 CLI 登录和项目配置。</translation>
    </message>
    <message>
        <source>Could not start %1.
%2</source>
        <translation>无法启动 %1。
%2</translation>
    </message>
    <message>
        <source>Could not communicate with %1.
%2</source>
        <translation>无法与 %1 通信。
%2</translation>
    </message>
    <message>
        <source>The project directory could not be found. Reopen the project.</source>
        <translation>找不到项目目录，请重新打开项目。</translation>
    </message>
    <message>
        <source>Changes in this turn exceeded the limit. Some files are missing from session changes.</source>
        <translation>本轮变更过大，部分文件未包含在会话变更中。</translation>
    </message>
    <message>
        <source>Could not send a request to %1.</source>
        <translation>无法向 %1 发送请求。</translation>
    </message>
    <message>
        <source>A message from %1 was too large.</source>
        <translation>%1 返回的单条消息过大。</translation>
    </message>
    <message>
        <source>%1 returned invalid JSONL data.</source>
        <translation>%1 返回了无效的 JSONL 数据。</translation>
    </message>
    <message>
        <source>%1 exited unexpectedly (%2). Check the launch arguments, sign-in status, and session settings.</source>
        <translation>%1 意外退出（%2）。请检查启动参数、登录状态和会话配置。</translation>
    </message>
</context>
<context>
    <name>Store</name>
    <message>
        <source>Incompatible workspace database.

%1

Quit Relay and back up its data folder. Move the database and any companion files to another folder, then restart Relay.</source>
        <translation>工作区数据库版本不兼容。

%1

请退出 Relay，备份整个数据目录，再把数据库及其配套文件一起移到其他目录，然后重新启动 Relay。</translation>
    </message>
</context>
<context>
    <name>TreeRow</name>
    <message>
        <source>Unstage file</source>
        <translation>取消暂存</translation>
    </message>
    <message>
        <source>Stage file</source>
        <translation>暂存文件</translation>
    </message>
    <message>
        <source>Reference in message</source>
        <translation>引用到消息</translation>
    </message>
</context>
<context>
    <name>WelcomePage</name>
    <message>
        <source>Open a local folder to work with Codex, Pi, or an ACP agent.</source>
        <translation>打开本地文件夹，开始使用 Codex、Pi 或 ACP 智能体。</translation>
    </message>
    <message>
        <source>Open project</source>
        <translation>打开项目</translation>
    </message>
    <message>
        <source>Settings</source>
        <translation>设置</translation>
    </message>
</context>
<context>
    <name>Workbench</name>
    <message>
        <source>Could not access local history. %1</source>
        <translation>无法访问本地历史记录。%1</translation>
    </message>
    <message>
        <source>now</source>
        <translation>刚刚</translation>
    </message>
    <message>
        <source>%1m</source>
        <translation>%1 分钟</translation>
    </message>
    <message>
        <source>%1h</source>
        <translation>%1 小时</translation>
    </message>
    <message>
        <source>Yesterday</source>
        <translation>昨天</translation>
    </message>
    <message>
        <source>New workspace</source>
        <translation>新工作区</translation>
    </message>
    <message>
        <source>Finish the task or respond to the pending approval first.</source>
        <translation>请先结束这个会话的任务或处理审批。</translation>
    </message>
    <message>
        <source>Keep at least one agent tab open in each workspace.</source>
        <translation>每个工作区至少要保留一个智能体标签。</translation>
    </message>
    <message>
        <source>Select an accessible local folder.</source>
        <translation>请选择一个可用的本地文件夹。</translation>
    </message>
    <message>
        <source>Added worktree %1</source>
        <translation>已添加工作树 %1</translation>
    </message>
    <message>
        <source>Worktree created at %1. Relay is retrying the workspace save. Keep this window open until it finishes.</source>
        <translation>工作树已创建在 %1。正在重试保存工作区，请稍后再关闭窗口。</translation>
    </message>
    <message>
        <source>Could not open the project folder.</source>
        <translation>无法打开项目文件夹。</translation>
    </message>
    <message>
        <source>This workspace still has running tasks or pending approvals.</source>
        <translation>工作区里还有任务或待处理的审批。</translation>
    </message>
    <message>
        <source>Workspace archived. Reopen it from History.</source>
        <translation>工作区已归档，可从历史记录重新打开。</translation>
    </message>
    <message>
        <source>The project folder is missing. Check the path or add the project again.</source>
        <translation>项目文件夹不存在。请检查路径或重新添加项目。</translation>
    </message>
    <message>
        <source>Open the permissions menu and confirm that the ACP program may manage access.</source>
        <translation>请在权限菜单中确认将权限交给 ACP 程序管理。</translation>
    </message>
    <message>
        <source>Copied to clipboard</source>
        <translation>已复制到剪贴板</translation>
    </message>
</context>
<context>
    <name>WorkbenchDialogs</name>
    <message>
        <source>History</source>
        <translation>历史记录</translation>
    </message>
    <message>
        <source>Settings</source>
        <translation>设置</translation>
    </message>
    <message>
        <source>Keyboard shortcuts</source>
        <translation>键盘快捷键</translation>
    </message>
    <message>
        <source>New workspace</source>
        <translation>新建工作区</translation>
    </message>
    <message>
        <source>Rename workspace</source>
        <translation>重命名工作区</translation>
    </message>
    <message>
        <source>Set model</source>
        <translation>设置模型</translation>
    </message>
    <message>
        <source>New Git worktree</source>
        <translation>新建 Git 工作树</translation>
    </message>
    <message>
        <source>Commit changes</source>
        <translation>提交变更</translation>
    </message>
    <message>
        <source>Confirm access</source>
        <translation>确认权限</translation>
    </message>
    <message>
        <source>Quit Relay</source>
        <translation>退出 Relay</translation>
    </message>
    <message>
        <source>Close</source>
        <translation>关闭</translation>
    </message>
    <message>
        <source>Model ID, or leave blank for the default</source>
        <translation>模型 ID，留空使用默认值</translation>
    </message>
    <message>
        <source>Workspace name</source>
        <translation>工作区名称</translation>
    </message>
    <message>
        <source>Enter a model ID supported by %1. It will apply on the next turn.</source>
        <translation>请使用 %1 支持的模型 ID。下一轮对话开始生效。</translation>
    </message>
    <message>
        <source>Cancel</source>
        <translation>取消</translation>
    </message>
    <message>
        <source>Save</source>
        <translation>保存</translation>
    </message>
    <message>
        <source>Agents or local commands are still running. Quitting stops these tasks and keeps your messages.</source>
        <translation>还有运行中的智能体或本地命令。退出时会停止这些任务，并保留已有消息。</translation>
    </message>
    <message>
        <source>Pi can use local tools and extensions to run commands, access the network, and change files outside the project. Some actions may run without approval. Relay provides no system sandbox. Only continue if you trust the project and program.</source>
        <translation>Pi 将能使用本地工具和扩展。它可以执行命令、访问网络和修改项目外的文件，部分操作不会请求审批。Relay 不提供系统级沙箱。仅在信任该项目和程序时允许。</translation>
    </message>
    <message>
        <source>The external ACP program manages file, command, and network access. It may change files outside this project without asking for approval. Only continue if you trust the project and program.</source>
        <translation>文件、命令和网络权限都由外部 ACP 程序管理。它可能直接操作项目外的文件，部分操作不会请求审批。仅在信任该项目和程序时允许。</translation>
    </message>
    <message>
        <source>Stop and quit</source>
        <translation>停止并退出</translation>
    </message>
    <message>
        <source>Allow for this session</source>
        <translation>允许此会话</translation>
    </message>
    <message>
        <source>New line</source>
        <translation>换行</translation>
    </message>
    <message>
        <source>Send / New line</source>
        <translation>发送 / 换行</translation>
    </message>
</context>
<context>
    <name>WorkspaceForm</name>
    <message>
        <source>Projects</source>
        <translation>项目</translation>
    </message>
    <message>
        <source>Add project</source>
        <translation>添加项目</translation>
    </message>
    <message>
        <source>Use current Git worktree</source>
        <translation>使用当前 Git 工作树</translation>
    </message>
    <message>
        <source>Agent</source>
        <translation>智能体</translation>
    </message>
    <message>
        <source>Workspace name</source>
        <translation>工作区名称</translation>
    </message>
    <message>
        <source>Leave blank to use your first message</source>
        <translation>留空时使用第一条消息</translation>
    </message>
    <message>
        <source>New Git worktree</source>
        <translation>新建 Git 工作树</translation>
    </message>
    <message>
        <source>Cancel</source>
        <translation>取消</translation>
    </message>
    <message>
        <source>Create</source>
        <translation>创建</translation>
    </message>
</context>
<context>
    <name>WorkspaceHeader</name>
    <message>
        <source>Rename workspace</source>
        <translation>重命名工作区</translation>
    </message>
    <message>
        <source>Unpin</source>
        <translation>取消置顶</translation>
    </message>
    <message>
        <source>Pin</source>
        <translation>置顶</translation>
    </message>
    <message>
        <source>Reopen</source>
        <translation>重新打开</translation>
    </message>
    <message>
        <source>Mark as done</source>
        <translation>标记为已完成</translation>
    </message>
    <message>
        <source>Copy workspace path</source>
        <translation>复制工作区路径</translation>
    </message>
    <message>
        <source>New Git worktree</source>
        <translation>新建 Git 工作树</translation>
    </message>
    <message>
        <source>Archive workspace</source>
        <translation>归档工作区</translation>
    </message>
    <message>
        <source>%1  ·  %2</source>
        <translation>%1  ·  %2</translation>
    </message>
    <message>
        <source>Needs approval</source>
        <translation>等待审批</translation>
    </message>
    <message>
        <source>Running</source>
        <translation>运行中</translation>
    </message>
    <message>
        <source>Default model</source>
        <translation>默认模型</translation>
    </message>
    <message>
        <source>Open session history</source>
        <translation>打开历史会话</translation>
    </message>
    <message>
        <source>Show sidebar</source>
        <translation>显示侧栏</translation>
    </message>
    <message>
        <source>Workspace options</source>
        <translation>工作区选项</translation>
    </message>
    <message>
        <source>Open command panel</source>
        <translation>打开命令面板</translation>
    </message>
    <message>
        <source>Open workspace folder</source>
        <translation>打开工作区目录</translation>
    </message>
    <message>
        <source>Commit</source>
        <translation>提交</translation>
    </message>
    <message>
        <source>Commit staged changes</source>
        <translation>提交暂存的变更</translation>
    </message>
    <message>
        <source>Show files and changes</source>
        <translation>显示文件和变更</translation>
    </message>
    <message>
        <source>Close tab</source>
        <translation>关闭标签</translation>
    </message>
    <message>
        <source>%1 %2</source>
        <translation>%1 %2</translation>
    </message>
    <message>
        <source>Command</source>
        <translation>命令</translation>
    </message>
    <message>
        <source>Add agent</source>
        <translation>添加智能体</translation>
    </message>
    <message>
        <source>All tabs</source>
        <translation>全部标签</translation>
    </message>
</context>
<context>
    <name>WorkspaceItem</name>
    <message>
        <source>%1 agents</source>
        <translation>%1 个智能体</translation>
    </message>
</context>
</TS>
