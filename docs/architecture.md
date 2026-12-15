# Relay architecture

## Workspaces and sessions

A workspace is one local folder. `Workbench::openWorkspace` resolves the folder with `QFileInfo::canonicalFilePath()`, so a symlink to an open folder leads back to the same workspace. SQLite enforces uniqueness on `workspaces.path`. When two paths differ only in case, Relay checks whether the filesystem resolves them to the same directory. Distinct folders on a case-sensitive volume keep separate workspaces. Each Git worktree has its own folder and workspace.

A workspace remembers the last session the user selected. Sessions share the files and Git state in that folder. Each session has its own title, agent, model, permissions, draft, messages, status and latest agent patch. The sidebar lists unarchived sessions under each folder, with pinned sessions first.

When several untitled sessions in one folder use the same agent, Relay shows their session numbers so users can distinguish them without exposing drafts. History searches match these displayed titles too. The first prompt or an explicit rename supplies the saved title.

`Store::changeSelection` saves the session change and the workspace and application selections in one transaction. `Workbench` updates the UI after the transaction commits. Archiving the active session selects the most recently updated session in that folder. If none remain, Relay switches to another workspace. If no sessions remain anywhere, Relay starts a new session in the original folder. The archive transaction checks whether this replacement is allowed before it changes the active session. A pending worktree can block the replacement even when the sidebar still shows a fallback. Selecting an archived session in **History** restores it.

## Source layout

```text
src/
├── app/                   Startup options, single instance, language and window layout
├── core/
│   ├── conversations.*    Turn scheduling, task state and approvals
│   ├── agentregistry.*    Agent discovery and creation
│   ├── profiles.*         CLI paths and arguments
│   └── git/               Repository scans, previews and write checks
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
├── viewmodels/            Selection, page state and session diffs
├── storage/               SQLite, workspace state and history search
├── rendering/
│   ├── markdown/          Markdown to Qt rich text
│   ├── highlight/         Syntax highlighting
│   └── diff/              Patch indexing and line previews
└── ui/
    ├── Main.qml           Main window and keyboard shortcuts
    ├── components/        Buttons, text, menus and paged output
    ├── shell/             Workspace folders, session rows and header
    ├── dialogs/           Session settings, Git forms, permissions and exit
    ├── pages/             Welcome, history and settings
    │   ├── chat/          Conversation, tool events, approvals and composer
    │   └── review/        File tree, changes and code previews
    └── themes/            Colors, type sizes, shortcuts and icons
```

## From prompt to saved reply

1. `Composer` sends the prompt to `Workbench::send`. The workbench checks the folder and permissions, builds a `Turn` and requests an adapter from the agent registry.
2. `Conversations` calls `Store::beginTurn` to save the user message, clear the draft and update the session in one transaction. The CLI starts only after the commit succeeds.
3. Each `Agent` handles one turn and reports the CLI session ID, text deltas, tool activity, approval requests, patches and completion. Codex and ACP share JSON-RPC request handling. Pi consumes its own RPC events. Approval buttons capture both the session ID and request revision on press and check both again on release. An expired or replaced request requires another click, even if the text is identical.
4. `StdioTransport` handles process startup, split UTF-8 sequences, JSONL frames up to 32 MiB and shutdown. `TaskProcess` uses a separate process group on Unix and a Job Object on Windows. To stop a turn, the adapter first sends a protocol interrupt. Relay terminates any remaining processes in the group after the timeout.
5. `Conversations` routes events by persistent session ID, including after the user switches away. It normally batches text every 50 ms and patches every 300 ms, then flushes pending updates at completion. If SQLite rejects a write, Relay retains pending messages, CLI session IDs and patches in memory and retries every 250 ms. The session must finish saving before it can start another turn. Forced termination can lose pending writes. A completed turn triggers a repository scan if its folder is still active.
6. Only the foreground session has a visible message model. Closing the window immediately saves the current draft. If a write is blocked, the window stays open with the original text and Relay retries. After a restart, the next turn uses the saved CLI session ID to resume context. Relay marks unfinished messages from an unexpected exit as interrupted.

## Long sessions and previews

`Messages` pages in both directions by SQLite message ID, 80 messages at a time. History search uses a read-only connection and discards stale results. A nonempty search returns the latest match in each of up to 200 sessions. Selecting a result loads the surrounding messages and uses the character offset to locate the matching page in a long message.

A failed page read in the current session preserves the visible messages, search position and paging controls. **Jump to latest** scrolls and follows new messages after a successful read. If SQLite is locked, try again after the lock clears. If the current reply is still saving, Relay retries automatically once it finishes.

Relay displays streaming replies as plain text and completed replies as Markdown. Messages over 16,384 UTF-16 code units use a paged plain-text view. Page boundaries preserve surrogate pairs, and copying includes the full saved message. Tool output also uses paging, with retention limits in each adapter. Markdown that exceeds the parser's complexity budget falls back to escaped source text.

`SessionDiff` indexes large patches in the background and rejects stale results by session and request revision. `Review::Patch` keeps file summaries and builds a line view only for the open file. Previews are limited to 512 KiB or 6,000 lines. The file tree shows up to 30,000 files and prioritizes changed files.

## Git and file operations

`Repository` holds repository and preview state on the main thread and schedules scans, previews and writes. Each background `Git::Project` operation uses an immutable snapshot. Rapid file selections keep only the latest pending preview request. Switching workspaces leaves an in-flight write running in its original directory. Relay uses relative paths with literal Git path matching and checks whether a file has become a directory before staging it.

A path can have both staged and unstaged changes. For example, after `git rm --cached`, the commit dialog and **Staged** show a deletion while **Unstaged** and **Files** show the untracked copy on disk. Changing the filter switches the preview to the corresponding diff if the path is still listed. Otherwise Relay closes the preview.

Relay compares staged changes before and after reading the change list. It retries the scan once if the index changes, then pauses commits and asks for a refresh if changes continue. The commit dialog records the review revision when it opens. A refresh invalidates confirmation only if the repository, commit target or staged changes differ. Staged lists, previews and commit checks include submodule pointers even when Git configuration hides them. Before signing, Relay rechecks the branch ref, full HEAD object ID and index. Commits require an OpenPGP signature.

Before submitting a worktree operation to Git, Relay blocks new sessions and prompts in the target folder and its subfolders. It checks both the stored path and its current destination because a folder may have been replaced by a symlink since it was opened. The same checks apply to running tasks and session archival during registration.

A failing `post-checkout` hook can leave a new linked worktree on disk. After a failed `git worktree add`, Relay checks that the checkout shares the source repository's Git common directory and has the requested branch checked out. Relay registers a matching checkout, shows the Git error and leaves the source dialog open. If registration must wait, the notice includes the target path, retry status and original Git error. A pre-existing target or a competing checkout from another repository or branch keeps its sessions.

Registration archives earlier sessions for the root and every previously opened subfolder, clears their saved selections and creates a fresh read-only session at the root in one transaction. Relay compares directory boundaries and checks case aliases against the filesystem. A similarly named sibling remains untouched. Earlier sessions and drafts are available in **History**. Reopening a subfolder starts a new session.

Relay switches from the source folder only if the original dialog is still open and the initiating session is still active. If SQLite is busy or the old checkout still has a running task, Relay keeps the target blocked, shows the path and retries registration every 500 ms. Other folders remain available. Retries never repeat the Git command. If the user is viewing the reused path when registration finishes, Relay saves the current draft and opens the fresh session there. The window waits for registration before closing.

## Where to make changes

| Task | Start with | CTest suites |
| --- | --- | --- |
| Add a CLI | [Agent](../src/agents/agent.h), [registry](../src/core/agentregistry.cpp), [settings](../src/ui/pages/SettingsPage.qml) | `agents`, `taskprocess`, `workbench` |
| Change Git previews or writes | [Git](../src/core/git), [review UI](../src/ui/pages/review) | `repository`, `repository_ui`, `filetree` |
| Change workspace or session selection | [Store](../src/storage/store.h), [Workbench](../src/viewmodels/workbench.cpp), [sidebar](../src/ui/shell/Sidebar.qml) | `workbench`, `repository_ui`, `instance` |
| Change history or paging | [Store](../src/storage/store.h), [messages](../src/models/messages.cpp) | `workbench`, `instance` |
| Change styling, language or layout | [theme](../src/ui/themes/T.qml), [startup and language](../src/app), [translations](../i18n/relay_zh_CN.ts) | `translations`, `scaling_*`, `snapshot_*` |
| Change Markdown or highlighting | [rendering](../src/rendering) | `transcript` with both presets |
