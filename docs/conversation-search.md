# Conversation search (P07)

Use **Search conversations** or Ctrl/Cmd + K to search Relay projects, conversation titles and messages. An empty query lists recent visits. Use the project selector to limit results to one project or independent conversations. Archived threads require **Include archived**. The sidebar's separate slash shortcut still filters the current list.

Use Ctrl/Cmd + F inside an open conversation, including a read-only archive. Find includes command output and text results from MCP, dynamic tools, web searches and function calls. It reads these directly from the conversation. Global results, including expanded matches, omit tool output. Find updates the count as replies stream in. Enter and Shift + Enter move through occurrences in reading order and wrap at either end. Escape closes the bar in place. A global jump creates a navigation entry. Find steps within the same visit do not.

## Storage and recovery

Schema 3 adds a per-thread work queue, display fragments and an external-content FTS5 trigram index to the Relay database. Upgrading from schema 1 or 2 queues available Relay conversations, including archives. The worker takes one thread at a time. Session registration, completed turns, history snapshots and changed catalog timestamps schedule work. It parses the P06 snapshot outside the database lock. Only changed fragment rows update FTS. A ticket check, stale row removal and publication of the new cut share a transaction.

Queries use a separate read transaction against the WAL database. The catalog defines visibility, archive state and ownership on every query. Project removal, missing rollouts and session deletion invalidate the ticket and cascade to the fragments. Restoring a project requests a fresh read. Titles and projects precede body-only matches. Within each tier, keyword results use the last send time or the creation time if there are no sends. Only the empty query uses visit order. Group pages contain up to 20 results. Expanded groups and Find request 50 occurrences at a time.

Search uses lowercase NFC display text, literal quotes and punctuation. A one- or two-character query uses SQLite `instr`. Longer queries first look for a quoted trigram phrase. If the candidate set reaches 1,024 fragments, a scoped scan takes over so common terms can stop after one page. All candidates are checked with `instr`. Offsets refer to UTF-16 display text. A second offset discounts whitespace introduced by the Markdown renderers around cells and blocks. Code language labels, tool arguments, reasoning, diffs and pending requests stay outside both searches. A hit inside a completed turn opens its **Worked** section and the matching output card. The other turns keep their current expansion state.

**Pause indexing** cancels the history read and leaves incomplete work queued across restart. **Retry** queues failed reads. **Rebuild index** discards derived fragment and FTS tables and queues fresh cuts. Both actions keep a paused queue on hold until **Resume indexing**. A failed read never publishes a partial conversation. In-thread Find can use the read-only history path while indexing is paused, pending or failed, and for running conversations.

## Protocol checks

Generated the experimental JSON schema with the workspace Codex CLI 0.179.0 on Linux. The description of `thread/list.searchTerm` limits it to extracted titles. The turn and item list requests accept cursor, limit and sort direction. Search uses the [P06 history reader](history-export.md) with full turn views and item paging. It introduces no new Codex RPCs. Scripted app-server tests exercise completion, archive, a failed continuation, retry and matches beyond page one. The archive test checks that Relay never resumes the thread or changes its session row.

## Reproducible local workload

Run `cargo test --manifest-path src-tauri/Cargo.toml --lib search_workload -- --ignored --nocapture` from the repository root. The test uses a disposable SQLite file with 1,000 conversations and 100 mixed-language fragments each. Every fragment contains the same Chinese terms. The test includes local session registration and Markdown parsing, without Codex RPC time.

A Linux debug run took 42.1 s to populate the database and 3.1 s to reopen it with schema and integrity checks. The main file measured 40,488,960 bytes before closing. The first 20 groups took 36 ms for 纪, 36 ms for 会议 and 50 ms for 会议纪要. A selective mixed query took 41 ms. These are single-run diagnostic measurements under concurrent build load. They do not measure desktop rendering or set a release threshold.
