# Release manual smoke checklist

Run this checklist on macOS, Windows, and Linux before promoting a release.

## Install and onboarding

- Install the package from the generated artifact.
- Launch Relay with `codex` missing and with version 0.178.x. Each state shows the blocking onboarding page and a working redetect action.
- With `codex login status` reporting `Not logged in` (for example when using an API key), confirm Relay still completes the app-server handshake and enters the workspace.
- Set a custom Codex path in onboarding/settings and confirm detection succeeds with either CLI sign-in or API key/custom-provider configuration.
- On macOS or Linux, install Codex through npm with Node on the login shell's PATH only. Open Relay from Finder or the desktop menu and check detection and a new conversation. Repeat with a custom path to a shim next to Node.
- On Windows, open the release build from Explorer. Check detection, redetection and opening a conversation with both `codex.exe` and the npm `codex.cmd` shim. No console window should flash or remain open.
- Confirm only one Relay instance can run; launching again focuses the existing window.

## Codex home and local database initialization

- Use a disposable app data directory and two test Codex homes A and B. Put development databases `relay.db`, `relay-conversations.sqlite3` and `relay-independent.sqlite3` in the app data directory and record their checksums. Start with `CODEX_HOME` set to A. Check the source in **Settings → Codex** and the new database in `A/relay/`.
- In A, add a project, start a conversation and save a draft with an attachment. Choose B and cancel once. Try a relative path, a missing folder and a file. Check that none change the saved selection. Enter a valid path with spaces or a `~/` prefix and save it. Check both paths. Closing the window and reopening it from the tray should still use A.
- Quit and restart with the same environment. Confirm B has its own empty sidebar, search, draft and default permissions. Language, theme and executable path should match A. Add the same project in B. Check that B cannot recycle a folder in use by A.
- Restore the default and fully restart. Check that A’s project, conversation, draft and attachment return, all old checksums are unchanged and unrelated work files are intact. Repeat without an environment variable to check the implicit default.
- With Relay using A, try a CLI wrapper that sets its own home to B. Detection should fail and A’s conversations should remain available in Relay’s history. Restore the normal CLI and check that detection succeeds.
- On a system that allows moving an open directory, rename disposable home A with a conversation open and create an empty folder at A’s old path. Try sending a message. Verify Relay rejects it before delivery. Restore the original folder and confirm retry sends the message once.
- Save a new home B, quit and replace B with a link to a third home before its first launch. Expect the recovery dialog and verify that the third home has no new Relay files.
- On a case-insensitive volume, quit Relay, change only the spelling of a home’s name from lower to upper case and restart. Check that the original sidebar returns and an independent conversation starts successfully.
- Remove a chosen test directory before startup. Repeat after moving only a previously opened database out of its folder while Relay is closed. Also try a separate disposable home with an unknown database schema. Verify the native error dialog identifies the failing path, no Codex process starts, and the folder is not recreated or the database replaced. Test choosing a valid folder, restoring the default and quitting. After recovering from a damaged database, verify that the healthy home allows new independent conversations and manual relocation while the option to recycle files stays unavailable. From a failed CLI probe, **Settings** should open the Codex tab directly.

## Independent conversations

- Start with no projects. Type a first message, attach an image, enable Plan with `/plan` and choose read-only access, then quit from the tray immediately. Restart and verify the draft and settings. Check that the working directory has not been created yet and that @ offers no files.
- Double-click Send. Check for one dated subfolder inside the system Documents folder under Relay, one thread and one first turn. Repeat the title in a second conversation and verify a distinct folder. Check file search against a file present only in the other conversation.
- Try setting the independent root to a conversation’s folder, a subfolder and an alias of either. Verify that Relay rejects each change. Check that locating a different conversation inside or above the first folder also fails. Repeat across two Codex homes. Verify both homes can use the same parent for separate conversation folders.
- Change the independent root in General. Rename a thread, reopen it, then open its folder from both the title bar and sidebar menu. Check the old path and verify a new thread uses the new root.
- Press Ctrl/Cmd+N from a project and check the independent draft. Use the project plus button and menu to return to the project draft. Switch between both, open a notification and verify approvals and queued messages stay with their threads.
- Move the disposable folder while Relay is closed. Reopen the conversation, locate the moved folder and retry. Verify the next turn uses the selected folder and does not change the permission preset.
- Fork the whole conversation. Check the shared-folder notice and reopen the fork to verify the reminder by the folder button. Archive the fork, delete the source and check the shared folder survives. Restore the fork and verify its files. Deleting the last thread keeps files by default. Only test the optional trash action with an isolated test bin. Confirm no option appears for a replaced folder, a link, an overlapping project or an unavailable trash service.
- Interrupt startup and first delivery using the scripted server. Retry explicit rejection, check persisted progress after restart and confirm a lost or malformed reply never sends a second request. Change the global permission default after a rejected first turn and verify the existing session keeps its original preset.
- Interrupt publication before the folder is registered, move the published folder and restart. Verify that Send stays disabled until you locate the folder. Check that no duplicate is created.
- Reject a first turn with explicit Full access, then change the session to Read only during retry preflight. Verify the outgoing sandbox is read-only. Change the app default to Full access, delete the empty thread and verify the open draft still retries with Read only.
- Try more than 1,048,576 characters, including attachment paths. Check that the draft survives and no folder is created. After a definite first-turn rejection, restart with an unpersisted thread. Check that a confirmed missing rollout permits retry in the original folder and an inconclusive error keeps the original thread ID.
- After a rejected first turn with an explicit sandbox, select Codex default. Verify that Relay blocks the live retry and offers an explicit preset. Select App default with Read only configured, reject the turn again, fail the first recovery read and edit the text after refresh. Change the global preset and restart. The next retry should still use Read only.
- Test a read-only trash location and a failed move. Verify the failure notice identifies where to look for retained files. After relocating a folder, confirm that it is treated as user-selected and cannot be trashed.

Linux only offers recycling with an existing private, writable FreeDesktop home trash on the same filesystem. macOS requires a file reference URL and a system trash location on the volume. Windows keeps the folder because this build has no verified recycle-only operation. Other unavailable or unverified configurations also keep the folder.

The Linux 0.179.0 protocol probe used a temporary Codex profile, a read-only sandbox and a local offline model endpoint. It confirmed a turn acknowledgement and history item, single-root file search, whole-thread fork with the same cwd and parent ID, archive and unarchive. A separate oversized rejection left no rollout after restart. Relay reused the folder and the replacement turn recorded read-only access. The probes did not exercise a model response or a system trash service.

## Local files and images

- In **Settings → General**, choose an installed source editor. Open Markdown links to `src/main.rs#L12`, an absolute path with spaces and `file:///…/src/main.rs:12`. Verify line 12 opens. Select an unavailable editor and check that Relay falls back to the system app. Check a PDF and a folder with the editor preference still set.
- Link to a file outside the working folder, then link to it through a symlink inside the folder. Both prompts should show the full resolved path. Cancel once and verify nothing opens. Confirm and verify the intended file opens.
- Select multiple images with identical names, then drop a mix of images, files and folders onto the composer. Check that dropping elsewhere adds nothing. Check the thumbnails, open an image at its original size, and press Esc. Verify that the draft survives. Send and verify that only the image files are copied into Relay and the other items retain their original paths.
- Check image thumbnails in history and open a generated picture at full size. Verify an outside Markdown image asks for confirmation and a remote image makes no network request.

## Forking at a message (P09)

Use a disposable profile with an independent conversation and a project with two folders. For both, send two turns. Include a Steer and an intermediate reply in one turn. Leave a separate unsent draft in the original.

- Fork at the final reply in the first turn. Check the new history ends at that reply. The sidebar Fork action should still include the entire conversation.
- Fork at the first user message, then at the second turn's opening message. Restart before sending. The first fork should have empty history and the second should have one turn. Each editor should contain just the chosen input and its attachment chips. Check that nothing was sent and the source draft remains intact.
- Open the fork menu on a Steer or intermediate reply. Cancel once. Then test each choice. One omits the entire turn and the other includes all of it. Neither choice should replay tools or copy the source queue, pending approvals, pin or unread state.
- During a running turn or approval request, check that forking is unavailable and the original task continues. After a manual interrupt, verify an earlier completed turn is usable.
- Fork an active Goal. Reopen the fork and refresh history. Check that the model is editable until the first message or an explicit Goal edit or resume. Edit the Goal without sending a message, then restart. While the Goal is active, the model should stay locked. Check that the sidebar send time did not change and no user message was added. Pause or clear the Goal, then reopen and verify it stays paused or absent.
- Rename the source and follow the updated link in the fork's header. Check the selected message is highlighted and Back returns to the fork. Archive the source and verify the link opens a read-only preview. Delete the source and check that the fork still shows its origin as unavailable.
- In a legacy conversation, fork a newly completed reply with a live ID that differs from its saved ID. Choose Refresh history in the dialog. Check that the dialog closes without creating a fork. Select the reply again and confirm the fork.
- Check the project fork's primary and additional folders. For independent forks, confirm the shared-folder warning and change a disposable file. Delete one fork and verify the original file and remaining conversation are usable. Repeat the recycle checks under Independent conversations.

### Codex 0.179.0 observations on Linux

The stdio app-server probes used temporary Codex homes, a read-only sandbox and a loopback model. For both legacy and paginated histories, `lastTurnId` included the named turn. `beforeTurnId` excluded it and all later turns, including when the selected turn was interrupted. Excluding the first turn produced an empty, resumable fork. Steer added another user item to the same turn. The protocol has no exact boundary inside a turn. Legacy live item IDs can differ from stored IDs, so refresh before retrying a position that cannot be resolved.

With `deferGoalContinuation: true`, an active Goal was carried into the fork. No automatic turn started during the fork or after resuming it. A separate run through Relay's Rust interface used these same disposable sources. Before the first input, through the first reply and through the turn containing Steer, the reopened forks contained 0, 2 and 5 items respectively. All six were idle. The empty forks retained the first input as a draft.

Relay checks the server version and reads the saved source and fork using the [history reader](history-export.md). It compares the saved items in order, including tool outputs omitted from the timeline. JSON object key order and item start timestamps may differ. A mismatched prefix or an inconclusive result stops registration.

An internal server error or project removal during the request can hide a successful fork. Check the reported thread ID or the Codex conversation list before retrying. Relay disables recycling for an independent folder with an unconfirmed fork, even after restart. Review any such folder manually when it is no longer needed.

## Drafts, reading position and navigation (P04)

- In an existing project thread, type Chinese text and an @ file path. Make a backward selection, paste an image and switch immediately to an independent thread. Type a different draft there. Check the Draft badges, switch back, close to the tray and quit. After restart, verify the last thread, text, image and selection. Repeat with each new-thread editor and during an app update.
- While composing with an IME, confirm Enter accepts the candidate and navigation shortcuts leave the composition alone. Remove an image from disk after saving. A failed send should keep the rest of the draft editable. Remove or replace the missing image and retry.
- Delay delivery and type another message before acknowledgement. Repeat with Steer, Queue and a send that the runtime routes into the queue. Reopen the thread and verify that only the submitted version was consumed. If the first send is rejected, restart Relay. Confirm the recovery preview shows the original and the editor still contains the newer draft. After clearing or sending the newer draft, restore the original and verify the text, attachments and selection without sending anything. After a lost acknowledgement, check history and the queue before any manual retry. In a new independent conversation, moving the caret after a lost reply and retrying must open the accepted conversation only once.
- Leave a long thread at the bottom, then partway through an older reply. Let another reply finish while viewing a different thread or while Relay is unfocused. Reopen and restart at each position. Confirm follow mode at the bottom, and a stable message and offset in history with an unread divider and a New messages button. Verify that foreground viewing clears automatic unread only when the reply is visible.
- Leave before the first reply finishes and allow two queued turns to complete. Confirm the divider stays at the first unread response. After a missed completion, refresh the thread and check the unread badge. Partially answer a pending question and reselect the same thread. Confirm the answer remains intact.
- Mark a conversation unread and restart. Mark it read and check that pending approvals, questions and drafts remain. Use the header arrows, Alt + Left/Right and both mouse side buttons across projects, independent threads and read-only archives. Check the prior position and draft on return, skipped deleted entries and an empty history after restart.
- Exercise a message jump with a stored bottom position, including within the current thread. Check that it highlights the requested item and further output does not pull the viewport down. After history compaction check the nearby fallback and notice.

### Protocol coverage

P04 uses the existing Codex app-server calls. The local 0.179.0 schemas require `threadId` and `input` for `turn/start`, plus `expectedTurnId` for `turn/steer`. Draft revisions, selections, navigation and reading positions stay in Relay. Scripted app-server tests cover delayed acknowledgements, stale turns, queue ordering, exit cleanup and uncertain delivery. SQLite tests verify that held drafts and the search index survive a restart, that accepted revisions disappear, and that queue insertion rolls back if draft removal fails. The frontend tests model viewport geometry. Native layout, IMEs, tray events and mouse buttons still require the desktop checks above.

## Projects and threads

- Add a project, rename it, open it in the system file manager, and remove it. Re-add the same directory and confirm its Relay threads return.
- Add two projects with the same primary folder. Save a different draft in each, remove both and re-add the folder. Cancel once, then choose the first project by ID. Only its threads and draft should return. Re-add the folder again to restore the remaining project automatically.
- Confirm Codex threads created in a TUI/CLI do not appear in Relay.
- With a project-specific Codex model and extra-high reasoning configured, confirm New thread displays both before sending and the values remain consistent after the first turn. Verify that an explicit Relay approval preset wins and selecting Codex default delegates permissions to Codex.
- Switch to a model that lacks extra-high reasoning. Confirm the displayed supported level is used on the first turn, in Plan mode and after reopening the thread. Return to the project model in an unsent draft and check that extra-high reasoning returns.
- In New thread, choose a model, reasoning effort, approval preset, and Plan mode before typing. Switch projects and back. Confirm the empty editor returns to defaults.
- Repeat with text or an attachment. Switch projects and restart Relay. Confirm the draft and its four settings return only for that project. Removing the last content resets the settings.
- Send a configured first message. Check that the first turn uses the selected settings, the reopened thread keeps them, and New thread starts with defaults. If sending fails, check that the draft keeps its settings.
- Send the first message and confirm the Codex thread appears immediately in the sidebar. Type a new draft before the reply arrives and check that it survives when you return to New thread.
- Open a slow thread and select New thread before it loads. Restart Relay and confirm it restores the draft.
- Fork a thread and reopen it before the Codex index updates. Confirm that readable history stays available.

## A03 Multi-folder projects

Use three disposable sibling folders A, B and C and a scripted app-server that logs requests. Put different text in `same.md` in A and B. Choose Workspace write.

- Start with A alone. Insert `@same.md` from search, then add B and C in Project Settings. Confirm the draft still points to A's absolute path. Search again, select B's result and check that the outgoing text identifies both files correctly.
- Hold a turn with A primary, queue a follow-up and pause the queue. Finish the turn, make B primary, resume and check the warning before confirming delivery. On the queued `turn/start`, check that `cwd` is B and both `runtimeWorkspaceRoots` and `sandboxPolicy.writableRoots` contain exactly A, B and C.
- Keep Relay visible beside a file manager. Move C offline. Refocus Relay and confirm it marks C unavailable and offers Locate in Project Settings. Search should omit C. Send again and verify B remains the working directory and both root lists contain only A and B. Restore C and confirm the next turn includes it again.
- Remove A from Project Settings. Verify A and its original `same.md` are intact on disk. Check that the next turn uses B and lists only B and C in both root lists. No turn should grant access to their shared parent.
- Start another project with A and B under Codex Default. Configure A for workspace write and B for read only. Switch from A to B and send. Confirm Relay keeps the draft and requests a retry. Check that retry resumes in B under read only before sending. Repeat with a queued message and confirm it waits for a new runtime without being marked as uncertain.
- Give A a text-only model and B an image-capable model. Switch an idle Plan thread from A to B. Confirm Add image works before sending. Restart Relay and verify the next turn uses B’s model and thinking level. Repeat with an explicit model and confirm it keeps a supported thinking level.

## Timeline and controls

- Exercise assistant streaming, reasoning, command output, file changes, MCP and dynamic tools, Plan updates and compaction markers. After success check that **Worked** hides progress while user messages, Steers, the final Plan and the answer stay visible. Check elapsed and local completion times. Repeat with failure and interruption and verify that work stays visible.
- Edit the same file twice. Verify that the **Diff** below the answer opens independently and shows the last aggregate. Reopen from history and inspect the available changes by file. Verify that a turn with no changes has no **Diff**.
- Handle two approvals of the same kind with different decisions, answer a question and handle an MCP form. Expand **Worked** after a refresh, a restart and in the archive preview. Each resolution should appear once under its original turn. Check that the records omit the command, answer, form contents and URL. Open a different conversation to check isolation.
- Open two different children from a single wait card. Check each name, assignment, status, available summary and read-only timeline.
- Copy a sent Steer and a turn-opening message into a draft containing text and an attachment. Check the draft, attachments, reference preview, history and absence of new sends.
- Open a reply with a wide Markdown table, task list, code block, and web link. Confirm horizontal scrolling stays inside the table and code block, copying the reply preserves Markdown, copying code omits the fence, and the link opens in the system browser.
- Change model, reasoning effort, approval preset, and plan mode; confirm changes persist and apply on the next turn.
- While running, queue three messages, steer another and remove the middle queued message. Interrupt. Send a new task manually and confirm the queue stays paused. Resume and check that each remaining message occupies its own turn in the original order. Repeat with a failed turn.
- With one model that reads images and one that reads text only: attach an image, switch to the text-only model and confirm that the message is held with a reason, also right after a restart. Steer a text-only turn with an image and confirm that it is refused. Queue an image followed by text. Pause the queue, finish the active turn, switch to a text-only model and resume. Both messages should wait. Switch back to a compatible model and explicitly resume.
- Hide Relay to the tray and reopen. The queue should remain. Quit with queued messages present, verify the prompt warns of discarding them without showing a count, then restart and check that the queue is empty. Repeat after a crash. Drafts should survive both cases.
- Archive and restore a thread with queued messages. Run `/compact` while idle and check that it leaves those messages queued.
- During a turn, try `/compact` with Enter, Ctrl/Cmd+Enter and both delivery menu actions. Confirm each leaves the command in the editor and explains why it is rejected.
- Drop a turn acknowledgement for a project draft and a queued message. Confirm a fresh Codex history read finds the original client ID. Remove that ID in the fixture and check that the same text still leaves delivery unknown. Review the original conversation, explicitly retry or discard the attempt. Verify a restart keeps the receipt only for the attempted queued message and discards queued payloads.
- Queue work during an active Goal. Verify the current turn can finish, the queue runs in order and the goal resumes only after the final success. Check that explicit pause, clear, completion and failure each prevent automatic resumption. Explicit resume during queue processing should wait for the last successful turn.

## Conversation export

- In English and Chinese, open the sidebar menu of an unread thread while another thread is selected. Export to Markdown. Check that selection and unread state stay unchanged and all four optional fields start unchecked.
- Export a long conversation with a table, quoted text, nested fences, task list and attachments. Compare the first and last turns and the attachment names. Archive it and repeat from the read-only header.
- Filter **Archived** and select several rows. Export one row, then check that only its conversation was saved and that the filter and selection survived. Repeat and cancel the export.
- Check each optional field independently. Export during streaming and check for one cutoff time and one copy of the partial reply. Verify queued work and drafts are absent.
- Cancel the native picker, decline replacement, and try a read-only destination. Check for an intact original after each attempt. Then confirm replacement and open the UTF-8 file.

## Composer commands and recovery

- Open `/`, `@` and `$` suggestions. Check arrow navigation, Tab, Enter and Escape. Press Enter while results are loading and verify no message is sent. Send an unknown slash command and compare the original text.
- Try `/plan <task>`, then use `/model`, `/permissions` and `/plan` while it runs. Each blocked command should keep the input. Change reasoning effort and verify it on the next queued turn.
- Use `/goal <objective>` in a new draft. Check pause, edit, resume and clear during execution. No action should interrupt the current turn. Open `/status`, `/mcp` and `/skills`, then close with Escape and inspect history.
- Keep `/status` open while a turn runs. Check the latest context reading and percentage against Codex's last token count and context limit. Compare account quota and reset times separately. Restart, reopen the conversation and check **Last recorded** before sending. Repeat after `/compact`. A new draft or a conversation without a reading should explain why usage is unavailable.
- Use `/new` with an existing project draft and check that its contents survive. Use `/fork` on a conversation with a paused queue and check that only history and settings carry over.
- Point Relay at an unavailable CLI. Open the read-only workspace, find an indexed message and copy a draft. Restore the CLI. Save a different Codex home and restart with a pending queue. Cancel once, then confirm. Check the new home and verify the queue stays empty after switching back.

## Approvals, questions, archive, and layout

- Trigger command, file, permissions, user-input, and MCP elicitation requests. Confirm choices come from Codex and responses unblock the turn.
- With another thread selected or the app backgrounded, check one notification after a single task, a full queue or a completed Goal. Interrupt a turn and expect silence. Fail a turn without a reply and check that no previous answer appears. Return to a focused conversation and verify it stays quiet.
- In **Settings → Notifications**, leave only approvals enabled, mute one project and hide content. Check that another project's approval shows only its status and opens the right conversation. Check that muted requests remain actionable in Relay. Restart and verify the preferences persist.
- Compare blocking and optional questions. Only blocking questions should trigger an alert or count as waiting. Check that a web search shows progress before it completes or fails.
- With Relay closed, archive and restore two registered conversations from another client. Restart and check that Relay follows both changes. Verify that other clients’ unregistered conversations stay out of the list.
- Pin a project conversation and an independent conversation. Verify the project entry and its pin share selection, unread, draft, interrupt and pending state. The independent conversation appears once. Check Ctrl/Cmd + 1–9 and the waiting counter count each thread once. Open a notification with the owning group collapsed.
- Drag pins and projects into a new order. Repeat with the Move up and Move down actions and the grip arrow keys. Cancel a drag with Escape. Resize the rail by pointer and keyboard, expand a project with more than five conversations, collapse other groups, hide the rail and restart. Check each saved setting and the fixed actions above and below the shared scroll area.
- Alternate replies, approvals, renames, reading and draft edits in two conversations. Order changes only on an accepted first message, send, Steer or durable enqueue. A later queue drain leaves the same order. Select an older conversation and collapse Show more. The selected entry remains visible.
- Open **Archived** in the footer. Search by title and filter by project or independent conversations. Check newest archive first, owner and date. Open a multi-turn preview, check both ends of the timeline, expand a command or diff, and confirm the composer is absent. Use Back and check the previous draft. Unarchive the preview to continue.
- Use **Select conversations** to archive several entries including an active turn and a pending approval. Confirm each blocked request stays actionable and no interrupt is sent. Simulate a Codex archive failure and verify the pending sync label, then reconnect and restart to check convergence. Confirm live external archive and restore events update the list.
- Restore a preview externally with a slow draft read. Reselect the conversation and check the saved draft appears before editing. Navigate back across a filter that hides the destination. In a long list, send from the bottom conversation and check its row remains in view when it moves to the top.
- Confirm a bulk delete and start a turn in a later target before its deletion begins. Verify that target is skipped, the turn continues and its failure is listed separately.
- Bulk restore several archives and check drafts, queues and working folders survive. Check no pin returns and no message is sent. Cancel a bulk delete, then confirm a smaller selection. Verify only those Codex threads and Relay records are removed, and working files remain. Check missing-thread cleanup separately.

The scripted app-server tests exercise `thread/archive`, `thread/unarchive`, `thread/archived` and `thread/unarchived` with the 0.179.0 protocol fixture. They check that refused archives send no interrupt, a read-only preview uses `thread/read`, and a queue drain does not advance the last user send time.

## Tray and shutdown

- Confirm closing the window hides Relay to the tray while a turn continues. Tray Show returns to the window.
- On Ubuntu, check that the tray menu shows both labels on startup and after switching between English and Chinese, including when the saved language differs from the desktop language.
- Quit with a running turn and confirm the warning, clean shutdown, and no automatic continuation after restart.

## Settings and appearance

- Verify light, dark, and system themes; Simplified Chinese, English, and system language; and fixed keyboard shortcuts.
- Verify default approval preset only affects newly created sessions.
- Add a folder that Codex does not know yet and whose `.codex/config.toml` defines an MCP server with a harmless command, for example one that creates a file. Start a session there with "Workspace write" and another with "Full access". Confirm the command does not run and Codex's own `config.toml` gets no `trust_level` for that folder.
- Check the updater panel reports the current version and handles both up-to-date and update-available responses.
- With a turn running, install an available update and confirm Relay warns, stops all Codex processes, installs, and relaunches without auto-resuming the turn.

## Conversation search (P07, A08–A10)

- Create independent, project and archived conversations with a repeated word in user text, replies, a Plan and an attachment basename. Include the same word in a command output, a diff, reasoning and an attachment directory. Verify that only the four message fields contribute global hits. Use Ctrl/Cmd + F to find the command output as well. Check highlighting in an automatically expanded turn. Try 纪, 会议, 会议纪要, a filename with a hyphen and underscore, quoted text, Chinese punctuation and both Unicode forms of café.
- Open Search conversations with the sidebar visible and with it hidden. Check recent visits, titles before messages, distinct groups for pinned conversations, project and independent scopes, categories and explicit archive inclusion. Expand results while editing a draft. Check selection, unread badges and the current conversation before opening a hit.
- Navigate with arrow keys and Enter. Choose the second occurrence inside a table, a long fenced code block and a collapsed Plan. Check the highlight and viewport through streaming updates, Back and Forward. In a read-only archive and a long active thread use Ctrl/Cmd + F, Enter, Shift + Enter and Escape. Check wraparound beyond 50 hits, preserved reading position and IME handling.
- Rebuild, pause mid-read, restart, resume and retry a damaged page after restoring the fixture. While indexing, send, archive, delete, remove a project and add it back. Check that partial results have a status, missing threads vanish and restored conversations appear once. Confirm no external CLI thread appears. See [protocol and performance checks](conversation-search.md).

## Conversation references (P08, A07, A11, A14)

- In a long reply, select text across bold words, a link and inline code. Try Copy selection and Quote selection, then copy a whole user message and check the Markdown. Quote an attachment-only message and verify only its name appears. Select part of a tool result and quote it into the draft. Check that tool arguments and reasoning have no quote action.
- Start a project draft with an existing selection and attachment. Open **Reference another conversation** and find an independent thread and an archive. Check explicit archive inclusion. Choose messages in reverse order, mix a partial selection with a Plan, then add an entire conversation. Check the source order, source and destination labels, preview, individual removal, and unchanged source unread and archive state.
- Switch drafts and restart. Follow **Go to source** and Back. Verify the selection, text and cards survive. Delete a disposable source and check the unavailable label and retained preview. Try a message over the limit and a failed send, then shorten and retry.
- Send a first message, follow-up and Steer with different excerpts. Include the literal text `/compact` and nested backticks. Queue several questions with distinct references, remove the middle one, and verify the ordering of the separate turns. Check an interrupted delivery after restarting. No entry should automatically resend. The next plain input should have no attached reference.
- Rebuild search, reopen the destination, find a sent excerpt and export the archived conversation. Check the source label, exact excerpt and role order. For an unnamed source with a private link in its first message, quote only a later reply and verify the link is absent from the destination export. Confirm directory permissions and attachment access stay with the destination. See [delivery and CLI checks](conversation-references.md).
