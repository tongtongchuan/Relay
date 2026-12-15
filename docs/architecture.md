# Relay architecture

## Workspaces and sessions

A workspace is one local folder. `Workbench::openWorkspace` resolves the folder with `QFileInfo::canonicalFilePath()`, so a symlink to an open folder leads back to the same workspace. SQLite enforces uniqueness on `workspaces.path`. When two paths differ only in case, Relay checks whether the filesystem resolves them to the same directory. Distinct folders on a case-sensitive volume keep separate workspaces.

A workspace remembers the last session the user selected. Sessions share the files in that folder. Each session has its own title, agent, model, permissions, draft, messages, status and latest agent patch. The sidebar lists unarchived sessions under each folder, with pinned sessions first.

When several untitled sessions in one folder use the same agent, Relay shows their session numbers so users can distinguish them without exposing drafts. History searches match these displayed titles too. The first prompt or an explicit rename supplies the saved title.

`Store::changeSelection` saves the session change and the workspace and application selections in one transaction. `Workbench` updates the UI after the transaction commits. Archiving the active session selects the most recently updated session in that folder. If none remain, Relay switches to another workspace. If no sessions remain anywhere, Relay starts a new session in the original folder. Selecting an archived session in **History** restores it.

## Source layout

```text
src/
├── app/                   Startup options, single instance, language and window layout
├── core/
│   ├── conversations.*    Turn scheduling, task state and approvals
│   ├── agentregistry.*    Agent discovery and creation
│   └── profiles.*         CLI paths and arguments
├── agents/
│   ├── agent.h            Common interface for one turn
│   ├── stdioagent.*       Handshake, timeouts, approvals and interruption
│   ├── jsonrpcagent.*     Request matching, notifications and server requests
│   ├── agentprogram.*     Executable and Node.js entry point resolution
│   ├── editpatches.*      Per-file edits from Pi and ACP tools
│   ├── codex/             Codex App Server
│   ├── pi/                Pi RPC
│   └── acp/               Agent Client Protocol
├── transport/             JSONL framing, process groups and shutdown
├── models/                Message window and file tree
├── viewmodels/            Selection, local files and session patches
├── storage/               SQLite, workspace state and history search
├── rendering/
│   ├── markdown/          Markdown to Qt rich text
│   ├── highlight/         Syntax highlighting
│   └── diff/              Patch indexing and line previews
└── ui/
    ├── Main.qml           Main window and keyboard shortcuts
    ├── components/        Buttons, text, menus and paged output
    ├── shell/             Workspace folders, session rows and header
    ├── dialogs/           Session settings, permissions and exit
    ├── pages/             Welcome, history and settings
    │   ├── chat/          Conversation, agent changes, approvals and composer
    │   └── files/         File tree and read-only file and patch previews
    └── themes/            Colors, type sizes, shortcuts and icons
```

## From prompt to saved reply

1. `Composer` sends the prompt to `Workbench::send`. The workbench checks the folder and permissions, builds a `Turn` and requests an adapter from the agent registry.
2. `Conversations` calls `Store::beginTurn` to save the user message, clear the draft and update the session in one transaction. The CLI starts only after the commit succeeds.
3. Each `Agent` handles one turn and reports the CLI session ID, text deltas, tool activity, approval requests, patches and completion. Codex and ACP share JSON-RPC request handling. Pi consumes its own RPC events. Approval buttons capture both the session ID and request revision on press and check both again on release. An expired or replaced request requires another click, even if the text is identical.
4. `StdioTransport` handles process startup, split UTF-8 sequences, JSONL frames up to 32 MiB and shutdown. `TaskProcess` uses a separate process group on Unix and a Job Object on Windows. To stop a turn, the adapter first sends a protocol interrupt. Relay terminates any remaining processes in the group after the timeout.
5. `Conversations` routes events by persistent session ID, including after the user switches away. It normally batches text every 50 ms and patches every 300 ms, then flushes pending updates at completion. If SQLite rejects a write, Relay retains pending messages, CLI session IDs and patches in memory and retries every 250 ms. The session must finish saving before it can start another turn. Forced termination can lose pending writes. A completed turn refreshes the file list and open file preview if its folder is still active.
6. Only the foreground session has a visible message model. Closing the window immediately saves the current draft. If a write is blocked, the window stays open with the original text and Relay retries. After a restart, the next turn uses the saved CLI session ID to resume context. Relay marks unfinished messages from an unexpected exit as interrupted.

## Long sessions

`Messages` pages in both directions by SQLite message ID, 80 messages at a time. History search uses a read-only connection and discards stale results. A nonempty search returns the latest match in each of up to 200 sessions. Selecting a result loads the surrounding messages and uses the character offset to locate the matching page in a long message.

A failed page read in the current session preserves the visible messages, search position and paging controls. **Jump to latest** scrolls and follows new messages after a successful read. If SQLite is locked, try again after the lock clears. If the current reply is still saving, Relay retries automatically once it finishes.

Relay displays streaming replies as plain text and completed replies as Markdown. Messages over 16,384 UTF-16 code units use a paged plain-text view. Page boundaries preserve surrogate pairs, and copying includes the full saved message. Tool output also uses paging, with retention limits in each adapter. Markdown that exceeds the parser's complexity budget falls back to escaped source text.

## Files and agent changes

`WorkspaceFiles` lists regular files in the active folder on a worker thread. The file tree and the composer's `@` suggestions share the same list of up to 30,000 relative paths. The scan includes hidden files, skips symlinks and `.git` entries, and does not interpret `.gitignore` rules. Opening a different workspace clears the old list and cancels the scan. Selecting a different file replaces the pending preview request.

**Files** shows the current contents of a file on disk. The preview rejects paths outside the workspace, directories and symlinks. Pressing `F5` refreshes the file list and any open file. The agent preview stays independent of these reads.

**View changes** appears above the composer when the current session has an agent patch with files to show. `SessionDiff` indexes large patches in the background and rejects stale results by session and request revision. `Review::Patch` keeps file summaries and builds the line view for the selected file on demand. Both kinds of preview are read-only and limited to 512 KiB or 6,000 lines per file. Switching sessions closes the preview.

## Where to make changes

| Task | Start with | CTest suites |
| --- | --- | --- |
| Add a CLI | [Agent](../src/agents/agent.h), [registry](../src/core/agentregistry.cpp), [settings](../src/ui/pages/SettingsPage.qml) | `agents`, `taskprocess`, `workbench` |
| Change file browsing | [WorkspaceFiles](../src/viewmodels/workspacefiles.cpp), [file UI](../src/ui/pages/files) | `workspace_files`, `workspace_files_ui`, `filetree` |
| Change agent previews | [SessionDiff](../src/viewmodels/sessiondiff.cpp), [agent changes](../src/ui/pages/chat/AgentChanges.qml), [patch parser](../src/rendering/diff) | `transcript`, `agents`, `workspace_files_ui`, `workbench` |
| Change workspace or session selection | [Store](../src/storage/store.h), [Workbench](../src/viewmodels/workbench.cpp), [sidebar](../src/ui/shell/Sidebar.qml) | `workbench`, `workspace_files_ui`, `instance` |
| Change history or paging | [Store](../src/storage/store.h), [messages](../src/models/messages.cpp) | `workbench`, `instance` |
| Change styling, language or layout | [theme](../src/ui/themes/T.qml), [startup and language](../src/app), [translations](../i18n/relay_zh_CN.ts) | `translations`, `scaling_*`, `snapshot_*` |
| Change Markdown or highlighting | [rendering](../src/rendering) | `transcript` with both presets |
