# Chat in a workspace

## Start a conversation

1. Click **Choose folder** and select a local directory you trust. The folder
   becomes the working directory for Codex. Use **+** next to **Workspaces**
   to add another folder. Selecting the same folder again opens its existing
   workspace. Relay reopens the last selected chat when you return.
2. Click **Add provider**. Enter a name, the base URL supplied by your
   Responses API provider, an API key and one or more model IDs separated by
   commas. For example, if the provider accepts requests at
   `https://api.example.com/v1/responses`, enter `https://api.example.com/v1`.
   Use HTTPS for remote providers. HTTP exposes your key and messages in
   transit.
3. Select the provider and model below the text field. Press **Enter** to
   send or **Shift+Enter** to insert a line break.

Codex can read files or run tools according to the permissions in Relay's
own Codex configuration. Your messages and context gathered by Codex can go
to the selected provider. Operations already allowed by Codex can run
without a prompt.

## Review an action

Click the shield in a chat to see its sandbox, approval policy and full
settings. Codex reports these when it starts or resumes the conversation.
When the sidebar shows **Waiting for approval**, open that chat and review
the request. You can work in other chats while you decide.

- Check the full command, working folder and any extra access requested.
  A command may run outside the sandbox. For process input, review what
  Codex wants to send.
- For file changes, review the paths and edits. **Allow folder access**
  may allow writes under the named folder for the rest of the session.
- **Allow once** applies to the displayed action. **Allow for this turn**
  grants the displayed extra permissions until the turn ends.
- Choose **Decline** to refuse the request. If Codex offers cancellation
  instead, **Cancel turn** ends the reply.

Relay sends a decision only to the original request. Stopping a reply,
disconnecting or resolving the request invalidates the prompt. Relay
declines unsupported or incomplete requests and shows a notice.

## Send images and read replies

Use **Add images**, drop files on the chat or paste an image into the
message field. Send up to four PNG, JPEG or WebP images per message, each
at most 2 MiB and 8,192 pixels on either side. You can send an image
without text. Select a thumbnail to preview it or **Remove image** to
remove it from the draft.

Relay checks the Codex model catalog. For custom models, you can also
mark **Text-only models** in the provider form. If support is unknown,
Relay warns you before sending. A text-only model cannot receive images.
Change models or remove the images to continue. If an image is missing
or damaged, remove it and add it again.

Replies stream as Markdown. Scroll up to pause automatic scrolling. Choose
**Jump to latest message** to follow the reply again. **Copy reply** copies
the Markdown source. **Copy code** copies just that code block. Relay skips
raw HTML and remote images. When you click a web link, check the displayed
HTTP or HTTPS address before opening it in your browser.

## Switch between chats

- Click **New chat** or **+** beside a workspace. Each chat can run one
  reply at a time. Switch to another chat to send a message while the first
  reply continues. The sidebar follows running replies and approval waits
  even after you switch chats. Relay automatically retries a failed status
  check without sending a message.
- **Stop reply** interrupts only the selected chat. The text received so
  far stays visible. If you stop before Codex starts the turn, Relay puts
  your input back in the composer. Click **Retry message** to send the same
  input again, or edit it and send a new message.
- If Codex accepts a stop but the final notification never arrives, Relay
  checks the conversation history. You can edit the draft while Relay
  checks. In the background, Relay reads only the turn ID and status. If
  the status is unknown, open the chat and click **Check again**.
- Choose another model from the same provider between replies. The next
  message uses that model and keeps the conversation context.
- You can change providers in an empty chat. Spaces and line breaks alone
  count as empty. If the chat has a draft, a pending reply or history,
  choosing another provider starts an empty chat in the same folder. The
  original chat keeps its draft and history.
- Select a past chat to load its latest messages. Click **Load earlier
  messages** at the top of the conversation to read more. If the sidebar
  shows **History unavailable**, click **Retry loading**. This reloads the
  conversation without resending a message. Your draft stays in the composer.

## Manage providers

Open **Providers** in the sidebar. **Set as default** selects the provider
for new chats. Existing chats keep their own provider and model.

When editing a provider, leave the key blank to keep the current key. A
replacement key applies to the next turn without restarting Codex. If you
remove a model, choose another model to continue its chats. Changing the
base URL requires a new key and creates a new provider identity. You can
still read chats bound to the previous address. Start a new chat to send
messages to the new address.

Relay stores keys in **plain text** in separate local files. Processes running
as your user can read them. Only enter keys in the provider form. **Remove
provider** removes the local key and disables sending in that provider's chats.
Revoke a key at the provider if you need to invalidate it.

## Appearance and shortcuts

Open **Settings** to choose English or Simplified Chinese and a light or
dark appearance. **System** follows your device. Relay remembers these
choices in the window's local storage.

| Action | Windows and Linux | macOS |
| --- | --- | --- |
| New chat | Ctrl+N | ⌘+N |
| Choose folder | Ctrl+O | ⌘+O |
| Toggle sidebar | Ctrl+Shift+S | ⌘+Shift+S |
| Focus message field | Ctrl+L | ⌘+L |
| Open settings | Ctrl+, | ⌘+, |
| Insert a line break | Shift+Enter | Shift+Enter |
| Stop the current reply | Esc | Esc |

Esc closes an open dialog or the sidebar in a narrow window first.
Pressing Enter to confirm an input method suggestion keeps the draft open.

## Local data and recovery

The [application data folder](install.md#local-files) contains the following
Relay and Codex data.

- `profile` contains `settings.json` with workspace paths, provider details
  and references to separate `.key` files. Relay uses directory mode `0700`
  and file mode `0600` on Unix, and a current-user access control list on
  Windows. The settings returned to the window omit keys and key references.
- `profile/chats.json` maps chats to workspaces and Codex threads. It stores
  the active chat, titles, provider and model selections, drafts, last
  outcomes and recovery data. This can include a pending message and partial
  replies that Codex may omit after an interruption.
- `profile/images` holds local image copies. Drafts reference those copies
  so you can move the original files. Relay clears unused copies on startup
  and can rebuild sent images from Codex history.
- `codex` is the bundled process's `CODEX_HOME`. Codex manages its configuration
  and conversation records there. Relay reads completed messages from Codex.

If a folder becomes unavailable, restore it at its original path or choose
another workspace. If Codex disconnects, click **Try again** to reconnect.
Relay checks the saved thread for the last turn before enabling another
send. Review the conversation before choosing **Retry message**. Relay
never automatically resends your input.

Relay saves drafts as you type and finishes pending writes when you close
the window. If saving fails, check disk space and file permissions, then
click **Try again**. **Close without saving** discards unsaved changes.
