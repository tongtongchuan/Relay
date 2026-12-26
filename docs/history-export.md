# Conversation history and Markdown export

## Reading a conversation

Use `RelayCore::read_history(thread_id)` for project and independent sessions, including archives. `history_archive_state` calls `visible_session` before reading and again before publication. It does not resolve a working directory. A removed project, missing session or arbitrary CLI ID cannot be opened by this path. Dropping the read future cancels paging and shuts down its temporary transport. A failed read returns an error without publishing a partial result.

- `HistorySnapshot` owns the timeline, ordered turn headers (including empty turns), title, running flag and capture time. A complete runtime copy is taken under one state lock. For an unloaded prefix the active turn comes from that copy and only earlier turns come from storage. A known gap in a live turn fails the read.
- `snapshot.fragments()` borrows the snapshot. Each fragment identifies the thread, turn, item, item position, role and content kind. Attachment chips also have an index. The source is timeline Markdown or a display name. Search the display text and pass half-open UTF-8 byte ranges to `source_ranges` for the corresponding source runs or `display_utf16` for browser text offsets. Keep runs separate across formatting. Table separators are synthetic. This mapping describes text, independent of viewport layout.
- Use the ordered headers and item turn IDs to verify boundaries. An intermediate item, temporary plan, or running turn does not establish a completed fork point.

## Codex CLI 0.179.0 checks

Generated the experimental JSON schema in a temporary directory. Probed stdio app-server in isolated Codex homes using synthetic legacy history and a loopback model for paginated history. No real account or user history was used.

A disposable Relay database also exercised the Rust reader against the same CLI. It read 615 items across 205 archived legacy turns, two items in an archived paginated thread, and three in a normal paginated thread. All three Relay session rows were unchanged.

| Probe | Observation |
| --- | --- |
| `thread/read` | Metadata-only reads returned empty turns. Including turns on a paginated thread emitted a deprecation notice. |
| `thread/turns/list` | Defaults to descending summaries. The sample summary omitted reasoning. Explicit ascending `full` returned 205 legacy turns in seven pages of up to 32, before and after archiving. |
| `thread/items/list` | Legacy history returned -32601. Paginated history returned item envelopes in ascending order. With limit 1, passing the opaque next cursor retrieved the reply after the input. Archive reads preserved the unread position and revision. |
| Output deferral | With command deferral requested, `thread/items/list` set `outputDeferred: true` on the outer `ThreadListEntry` and returned null output. The nested `commandExecution` item has no such field in 0.179.0. Omitting deferral and requesting full turns both returned the saved output. |
| Local image | A synthetic `会议.png` retained its Unicode basename in `thread/read`, full turn pages and item pages. Codex persists the local path without a separate display name. A name already lost to an older paste operation cannot be reconstructed. |
| Running turn | A streamed reply delta was visible to the runtime while all three read APIs still returned only the persisted user input. After completion the reply appeared once. |

The adapter requests full turns and uses per-turn item pages for incomplete views. It checks the initial paginated turn header, reverse turn order, summary item IDs and types, and item revisions when supplied. Legacy threads can lack a revision. No API can reconstruct output that Codex never persisted, nor detect a record silently omitted by every view. Unexpected deferred output, inconsistent views and broken cursor chains fail closed.

Every acknowledged start and Steer must have its own user item in the frozen turn. The persisted inputs must agree with the frozen input sequence before the stored prefix is attached. If a notification is delayed or storage has advanced past the snapshot, retry the export. An unassignable reply, plan or command delta invalidates the live cut until the gap can be resolved from storage. Empty historical turns and Codex-initiated compactions do not require a user message.

If completion arrives before all acknowledged inputs, Relay keeps the minimum user item count for that turn in memory across resync, runtime closure and archiving. A read still fails if the saved turn falls short. This check cannot survive an application restart. When a full completion supplies a previously missing item, its position in that turn takes precedence over notification arrival order.

Search fragments number footnotes in first-reference order and include only referenced definitions. Inline code maps each visible run separately across line breaks, quote prefixes and escaped table pipes. The export escapes raw HTML outside code so an unfinished HTML block cannot hide later speakers.

## Markdown example

````md
# 季度会议

## 用户

请整理会议纪要。

- **附件** 议程.txt

## Codex

| 事项 | 负责人 |
| --- | --- |
| 编写摘要 | 小林 |

## Plan

- [ ] 发送摘要
````

An in-progress export includes an RFC 3339 cutoff. Timestamps prefer the envelope start, then the item's own start and finally the turn start. Link references and footnotes are scoped to their message. Optional tool entries include the name and status, with commands and their saved output in separate fences. Raw MCP payloads, settings, permissions, queue and draft records stay outside the file. Recognizable credential patterns are masked, but user-authored prose and selected tool logs can contain other sensitive information. Review the file before sharing.
