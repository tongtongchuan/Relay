# Relay

Relay is a Qt Quick desktop client for Codex. It connects to the local CLI
on launch. Choose a folder, send a plain text message and follow the reply
as it arrives. You can draft a multiline message even while offline.
Relay keeps recent messages and the current draft in memory. The CLI manages
its own history. Relay does not load earlier chats in this build.

## Build and run

Use C and C++20 compilers, CMake 3.25 or newer, Ninja, and the Qt 6.12.1 desktop SDK.
The UI uses Qt Quick, Qt Quick Controls, Qt Quick Dialogs and the SVG image
plugin. Tests use Qt Test and Qt Quick Test. The live connection was tested
with `codex-cli 0.177.4` on Linux.

CMake uses an installed yyjson package when available. Otherwise the first
configure downloads a pinned yyjson 0.12.0 source archive and verifies its
SHA-256 digest. For offline builds install the development package or set
`FETCHCONTENT_SOURCE_DIR_YYJSON` to an extracted source tree.
See [the yyjson license](licenses/yyjson.txt).

On Linux, run these commands from the repository root. Adjust the first path
if you installed Qt elsewhere.

```sh
"$HOME/Qt/6.12.1/gcc_64/bin/qt-cmake" -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build --parallel
./build/relay
```

You can also open `CMakeLists.txt` in Qt Creator and select the Qt 6.12.1
desktop kit. This build has been tested on Linux. Windows and macOS builds
still need verification.

## Check the connection

Click **Codex** at the bottom of the sidebar to see the connection status,
selected executable, CLI version, effective `CODEX_HOME` and account status.
The dot is green when connected, amber while connecting and red when
offline. A green dot means the local server responded. When the server
requires authentication, Relay shows **Signed out** for both a missing
`account` and an explicit `null`.

Relay looks for `codex` on `PATH`. On Unix it also checks `~/.local/bin`,
`~/.cargo/bin`, `/opt/homebrew/bin` and `/usr/local/bin`. Use **Choose file…**
to select a trusted Codex executable. The window can request a file picker.
C++ owns the Qt Quick dialog and reads the path only when you confirm
your choice. Relay runs the selected file with `--version`
and saves the choice only after a successful connection. If that file
becomes unavailable, choose another file or click **Use auto** to resume
discovery. **Retry** and **Reconnect** keep the current draft.

The CLI inherits Relay's environment and uses its own configuration and
credentials. Relay checks the version, starts `codex app-server --stdio`
and performs the [App Server handshake](https://learn.chatgpt.com/docs/app-server)
with `initialize` and `initialized`. The server must report an absolute
filesystem path for `codexHome`. Relay does not require the directory to
exist. It requests `account/read` with `refreshToken` set to `false`. The
window shows the account type or sign-in status. Raw error bodies, account
email addresses and credentials stay out of the UI.

On reconnect or window close, Relay closes the server's input and allows
1.5 seconds for the child to exit before terminating it. Cleanup runs on
the I/O thread even if the window releases its connection object early.

## Start a chat

Once Codex connects, click **+** beside **Projects** in the sidebar. Select a
local folder and click **Open project**. You can also press `Ctrl+O` with
the sidebar open or closed. The header shows the project name and the
working directory returned by Codex. Open the Codex connection details to
view or copy a long path. Cancellation leaves the current chat and draft
untouched.

Each confirmation requests a new chat with `thread/start`. Relay passes
the selected path as `cwd`, requests the `read-only` sandbox and sets
`approvalPolicy` to `never`. Relay reads the thread ID, effective `cwd`,
provider and model from the matching response. Starting a chat does
not send your draft to Codex.

Click **+** again to start another chat. Relay keeps the current chat
visible and holds any changes to its settings until Codex answers. If
Codex closes the new chat before confirming the start, Relay cancels the
switch. If both chats have closed, Relay clears the selection. A failed
start leaves your draft and cursor in place.

If Codex reuses the current chat ID, Relay rejects the switch and keeps
the original folder, model and messages. You can continue in the original
chat if its settings remain unchanged. If Codex also reports a different
folder, provider or model for that ID, Relay cannot tell which chat
the settings belong to. It blocks further sends and keeps the draft.
Use **+** to open a new chat with a distinct ID.

If a start times out, Codex may have created the chat. Relay does not
resend the request. Reconnecting clears the active chat and preserves
the draft.

After a successful switch, Relay unsubscribes from the previous chat.
The new chat stays active even if Codex does not confirm the unsubscribe.
If the start reply has a missing or invalid working directory or model
provider, Relay keeps the current selection and tries to unsubscribe
from the unused chat. Connection details show separate warnings for
unconfirmed attempts to leave a previous chat and an unused chat.
Each warning appears once per connection.

Interactive approvals are unavailable. If Codex requests approval, Relay
declines command and file changes and grants no additional permissions.
Relay shows a notice above the editor only after the complete denial
enters the write queue. This does not confirm receipt by Codex. Relay
checks the originating chat and turn when available. If a request names
a turn while a send is awaiting confirmation, the notice waits for a
matching turn ID. The denial itself goes out immediately.
If the reply cannot be queued, Relay disconnects and reports that the
denial was not sent. Notices omit request contents. **Dismiss** applies
only to the notice you pressed. If a later denial fails while the window
is catching up, the failure stays visible.

## Send a message

Relay uses the CLI's existing authentication and model settings. If the
account shows **Signed out**, sign in with Codex and reconnect. Sending
pauses while Relay checks the account, including any follow-up read.
If the account refreshes between submission and dispatch, Relay keeps
the draft and asks you to check the account before sending again. This
applies even if the displayed account type stays the same. For example,
Codex can report two different API keys under the same **API key** label.
When authentication is required, Relay recognizes ChatGPT, API key,
Amazon Bedrock and Google Cloud accounts. Providers that report no
sign-in requirement can also receive messages.

Before sending, check the folder in the header and the provider and model
next to **Read-only**. Click **Codex** to see the full path, names and
account. If the start reply omits the model name or returns an invalid
one, Relay displays **Unknown model** and keeps the usual sending rules.

Relay follows `thread/settings/updated` for the active chat. A folder
change updates the header and sidebar without clearing the conversation.
Relay also accepts updates that supply just the folder or just the
provider and model together. An invalid update leaves the previous
settings in place and adds a warning to the connection details.
If the folder, provider or model changes while your message is waiting
to be sent, Relay keeps the draft and asks you to review the changes
before sending again.

Press **Enter** or click the arrow to send. **Shift+Enter** inserts a new
line. During input method composition, Enter is reserved for the input
method. Empty and whitespace-only messages cannot be sent. The size limit
is 131,072 UTF-16 code units. Text keeps its line breaks and spacing,
including non-breaking spaces in pasted text.

The editor keeps the draft until Codex accepts the request, then clears
the draft and its undo history. A rejection leaves the draft ready to edit.
If Codex does not confirm the send, check Codex before opening a new chat.
Relay never resends a message automatically.

Once Codex accepts the message, you can type your next draft while the
reply streams. Wait for the reply to finish before sending again or
switching projects. Follow-up messages use the same chat. Scroll up to
read earlier messages, even while waiting for send confirmation. If a
reply above the viewport changes or you resize the window, Relay keeps
the same visible block and scroll offset when the new layout allows. Click
**Jump to latest** to resume following the output. Starting another chat
clears the displayed transcript.
There is no stop button in this build.

For long conversations Relay keeps up to 4,194,304 UTF-16 code units,
8,192 display blocks and 8,192 indexed items, including prompts. Relay
checks all three limits after each batch of changes. If a batch exceeds
a limit, Relay removes complete older turns and shows a notice at the top.
This only affects the display. The CLI still manages the conversation.
Each block holds up to 2,048 UTF-16 code units. Block boundaries keep
grapheme clusters such as accented letters and joined emoji together.
If a single cluster exceeds the block limit, Relay splits it at a Unicode
code point boundary. Mouse selection works within a block.

Sending uses your configured provider and may consume quota. Relay requests
a read-only sandbox with network access disabled for sandboxed commands
and sets the approval policy to `never`. The CLI still contacts the model
provider to process the conversation.

## Run the checks

The protocol tests use uv and Python 3.11 or later. Prepare the locked
environment once before running the offline checks. A release build with
`-DBUILD_TESTING=OFF` does not need uv, Python or a local Codex installation.

```sh
uv sync --locked --project tests/protocol
```

```sh
cmake --build build --target all_qmllint
ctest --test-dir build --output-on-failure
```

Use `ctest --test-dir build -R window` to run the window tests offscreen
with a simulated connection. The test runner creates a temporary project
folder with Chinese characters and a space in its name.

Local test programs exercise the transport and simulate the CLI and app
server. These tests run without Codex, credentials or network access. Use
`ctest --test-dir build -R 'transport|connection|workspace|chat|turn' -V`
to inspect the communication tests. The chat tests also load the real
window and deliver input method events to its editor.

Use `ctest --test-dir build -R 'core|presentation|protocol' -V` to check
turn attribution, UI behavior and the actual wire exchange separately.
The core tests need only Qt Core and Qt Test. Presentation tests feed
typed events to the model, change translations and exercise the Dismiss
button in a real offscreen window without a server.

### Protocol fixtures

`ctest --test-dir build -R protocol -V` runs the real client against the
stdio peer. It checks the expanded frames in both directions, including
a reverse approval that reuses a pending client ID. The test first rejects
two incomplete results, a mistyped approval decision and a notification
with a non-integer timestamp from `faults.json`.
Only this test records traffic, inside a temporary directory. Failures
identify the frame number, original method and field path.

In `tests/protocol`, `methods.json` selects the request and notification
branches by direction and maps requests to result definitions. The checker
validates both the shared envelope and the selected method's fields.
The generic JSON-RPC result accepts any value. The checker therefore looks
up the original method separately for each side. Normal fixtures live
in `sample.json`. The first turn mixes a prompt, a declined command, a
tool result and a reply. The second follows the event order recorded with
an isolated CLI and a local test provider. A separate replay inserts a
future item from `compatibility.json` and checks its position.
The timing, malformed input and process control tests can
intentionally violate the pinned schema.

For a CLI upgrade run `python3 tests/protocol/pin.py` with the intended
`codex` on PATH. Review the version and SHA-256 digests in `manifest.json`
and the generated reference closure in `schema.json`. Check required
fields, nullability and enum changes before updating affected fixtures.
Rerun the protocol and behavior tests together.

### Desktop checks

To check desktop behavior, type a few lines immediately after launch.
Toggle the sidebar with its button or
`Ctrl+B`, then resize the window. The editor should keep the text, cursor
position and focus. Narrow windows start with the sidebar hidden and remember
their own sidebar state until you exit.

To check folder selection with a real CLI, use an isolated `CODEX_HOME`
and choose a folder with a name such as `演示 项目`. Check the full path in
connection details. Try cancelling the picker and switching folders. Keep
typing at the original cursor position after each action.

For a live conversation check, use a signed-in CLI and an empty temporary
project. Send a short prompt with a test word, then ask for that word in
the same chat. Check that each prompt appears once and the final reply
replaces the partial text. This check is separate from CTest.

## Runtime components

- `relay_transport` owns the child process, byte framing and write queue.
- `relay_codex` decodes RPC messages, correlates requests and translates
  protocol fields into typed events. It depends on transport and core.
- `relay_core` reconciles events and decides which actions are available.
  A submission identifies a connection and generation, local chat,
  server thread and request. Each turn and item has an ID, status and
  revision. The ordered item index is independent of text layout.
- `relay_presentation` turns state and issue codes into translated labels
  and list model updates. Diagnostics retain category counts and stderr
  byte totals. They never store raw errors, messages or provider output.
- `relay_app` connects the models and the I/O worker. The worker checks
  the same submission rules again before writing to the child.

The timeline displays the prompt and assistant text. Commands, tool
results, plans and file changes keep their places in the item index.
Unknown types keep a placeholder with no payload. The index stays in
memory for the same lifetime as the displayed conversation.

## Process communication

`JsonLineProcess` starts one child directly with `QProcess`. It sends one
compact JSON object per line on stdin and reads stdout as UTF-8 bytes.
The write queue holds at most 1 MiB, including line endings. If a complete
record cannot fit, the transport rejects it before writing any part of it.
The connection reports a write failure and closes the affected session.
Only a complete line ending in LF is parsed. A CR before LF is accepted.
The reader frames raw bytes and skips lines over 16 MiB. The protocol
decoder uses yyjson to parse each complete record once. Malformed objects,
duplicate keys and nesting beyond 128 levels are rejected independently.
A partial line at exit is reported and discarded.
Connection details show each rejection category once per connection.
RPC methods accept an optional parameters object. IDs can be strings or
integers. Error replies require an integer code and a string message.
Relay checks numeric `id`, `params.requestId` and `error.code` fields as
signed 64-bit integer tokens before converting the values for Qt.
These fields cannot use decimal points or exponents. Other numbers are
unaffected. Skipping an invalid record leaves the pending request and its
original deadline intact.

Process I/O, JSON decoding and RPC dispatch run on a dedicated thread.
The window receives status updates tagged with a connection generation
and discards updates from previous attempts. The data directory is available
as soon as initialization succeeds. A burst of account updates triggers
one refresh and, if the authentication mode changes, one final read.
This limit applies whether updates arrive before or after each reply.
Updates within 250 ms of a refresh or final reply count toward the same
burst. An update without `authMode` can trigger the first refresh but
preserves any mode already reported in that burst. When the refresh
starts without a mode, Relay uses the returned account to identify
matching notifications on either side of the reply. A change such as
an explicit `null` after a ChatGPT login can still trigger the final
read. A later notification can start a new refresh. Even after the read
limit is reached, a sign-out prevents a stale reply from re-enabling
sending for a provider that requires authentication.

Each account response gets a local revision number. Before writing a
`turn/start` request, the I/O thread compares the revision, chat ID,
folder, provider and model with the values at submission. This check
requires no credentials, email addresses or account IDs in the window.

The transport reports only the number of bytes read from stderr to avoid
exposing sensitive diagnostics. The RPC layer matches responses by ID,
handles notifications separately and rejects unsupported server requests.
Server requests can use the same ID as a pending client request. Relay
answers each approval ID at most once per connection. It keeps SHA-256
digests of answered and resolved IDs for the life of the connection.
Hashing the JSON representation keeps numeric and string IDs distinct
without retaining request bodies. A resolution needs a valid thread ID
to suppress a later request.

The set holds 4,096 distinct IDs. At capacity, Relay still recognizes
duplicates. On the next unseen approval or resolution ID, Relay reports
the limit and disconnects without replying. This prevents an old request
from receiving a second answer. Reconnect to start with an empty set.

While waiting for a `thread/start` reply, Relay tracks up to 256 distinct
IDs from `thread/closed` notifications. If more arrive, Relay keeps the
current selection and reports that it cannot verify the new chat. The
next start uses a fresh set. For both this overflow and incomplete start
replies, Relay tries to unsubscribe from the unused chat only if its ID
is valid, distinct from the active chat and not already known to be closed.
For `thread/unsubscribe`, the accepted statuses are
`unsubscribed`, `notSubscribed` and `notLoaded`.

The version check, server launch and each RPC request have individual
10-second timeouts. For `turn/start`, the timeout applies to the initial
response. Generation can continue after that deadline.

Only a matching `turn/start` response binds a turn ID. Relay buffers up to
1,024 early items and lifecycle events while awaiting the response. It
matches updates by chat, turn and item, batches new text over 20 ms
and flushes any remaining text at completion. Only the new suffix crosses
to the window for a streaming append. The list lays out the changed tail
and any new blocks. A user message echo binds the server item ID to the
local prompt without displaying it twice.

An in-progress start reply can fill an empty placeholder from
`item/started`. It leaves streamed text and completed items intact.
`item/completed` can replace the partial text for that item. A full
snapshot that covers all known items determines their order,
even while a turn is in progress. A missing `itemsView` defaults to
`full`. Summaries and incomplete lists preserve the existing order and
append new items. Empty text in a summary or incomplete list cannot
erase an existing reply. If `itemsView` is invalid, Relay warns, keeps
valid text corrections and leaves the existing order intact.

If `turn/completed` arrives before the `turn/start` response, Relay applies
the completion first. An in-progress response can still add missing items,
fill empty placeholders or supply an order when the completion provided
none. A terminal response can correct the text and supply a new full
order. Relay checks the combined length once before applying the changes.
If the two terminal statuses disagree, Relay flags the conflict, keeps
the corrected text and warns that the turn may have failed or been
interrupted. Both statuses indicate that the turn has ended, so you can
send a follow-up.

Relay checks the turn ID and status separately from the snapshot. A
malformed item list or invalid agent message triggers a protocol warning
and discards all corrections in that snapshot. A valid start response
can still confirm the send. A matching completion releases the chat and
keeps its final text even if the start response arrives later with a
broken snapshot.

Relay limits early text and the assembled reply to 524,288 UTF-16 code
units each, with up to 256 server items per turn. If a limit is exceeded,
Relay reports the problem and blocks further sends in that chat. This
does not cancel work running in Codex.
