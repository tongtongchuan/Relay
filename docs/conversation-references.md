# Conversation references (P08)

Use **Quote** on a user message or reply, or select part of the rendered text and choose **Quote selection**. Copying a whole message keeps the original Markdown. Quoting uses the displayed words, with separate rows and cells for tables and checked or unchecked markers for tasks. The selection controls also work in the source picker.

Use **Reference another conversation** next to the attachment button to search from the current draft. Enable **Include archived** to see archived sources. Check one or more messages, select an excerpt within a message, or use **Entire conversation**. The picker uses the read-only history reader and presents messages in conversation order. It includes user text, replies, Plans and attachment names. It skips tool details, hidden link destinations, file contents and previous reference blocks.

**Add to draft** appends the selection to the current draft. Each card retains its own text, conversation title, owner, role and position. **Preview message** shows the outgoing question, excerpts and any file markers from the destination draft. **Go to source** visits the original message. Back restores the destination draft. When the source disappears, review the saved excerpt in the preview or remove the card. The picker never follows changes to an already selected message.

## Delivery and storage

- Relay renders references as fenced, explicitly untrusted text in a single user input. It lengthens the fence around embedded backticks. Only the excerpt and its role label are added to the question. Project names, source titles, IDs, source files and permission settings stay local. A message containing references and the literal text `/compact` is an ordinary submission.
- Preview, first sends, subsequent sends, Steer and the durable queue share the Rust formatter. The Codex limit of 1,048,576 Unicode scalar values includes formatting and any destination attachment markers. Relay checks the assembled message before delivery and the merged queue before consuming another draft. It never truncates excerpts. Each queued question keeps its own ordered snapshots until the claim is assembled.
- Schema 4 adds a local table keyed by destination thread and Codex client message ID. A destination owns its snapshots independently of the sources and search index. Relay writes the link before dispatch, removes it on definite rejection and retains it on an uncertain outcome. Existing receipt and queue claim rules still govern retries.
- Search and export use the visible text in the destination history. If the client message ID and the ordered blocks match the local snapshots, Relay can also display source links and include explicitly named sources in Markdown. Generated titles can contain unselected text from a first message. Exports use “Untitled conversation” for those sources and for older snapshots where the origin of the title is unknown. Without the metadata the excerpts remain readable. Looking up a link for display or export requires no source history read.

## Codex CLI 0.179.0 verification

On Linux a disposable Codex home used the bundled CLI in read-only mode with a loopback mock Responses provider. The ordinary schemas for `turn/start` and `turn/steer` both accept `clientUserMessageId`. The probe sent a literal `/compact` with a fenced Chinese excerpt, steered with a second excerpt, then started a plain turn. The provider received the two distinct inputs as user text. The next user input contained only the new question. Earlier messages remained in conversation history.

After an app-server restart, ascending full `thread/turns/list` pages retained both distinct `userMessage.clientId` values and the original text. The plain message had no client ID. Relay uses this path without the experimental `additionalContext` field. Scripted integration tests also cover lost queue acknowledgements, deletion of an archived source, an index rebuild and reopening the destination.
