# Running local agents in Relay

Install the CLI and sign in from a terminal. In **Settings**, enter the absolute path to its executable. If you leave the field blank, Relay looks for the default program on its own `PATH`. Desktop launchers may inherit a different `PATH` from your terminal. The availability indicator checks the local program. Each CLI handles authentication and model access.

| Setting | Codex | Pi | ACP |
| --- | --- | --- | --- |
| Default program | `codex` | `pi` | `acp-agent` |
| Launch | `app-server --listen stdio://` | `--mode rpc` | An external program serving ACP v1 over standard input and output |
| Resume | Codex thread ID | Pi session ID | The program must advertise `session/resume` or `session/load` |
| Model | Resolved by Codex | CLI model expression, optionally with a provider | A model ID offered by the program |
| Reasoning effort | Passed to `turn/start` | Passed to `--thinking` | Program default |

Use an executable CLI on Linux and macOS or a native `.exe` on Windows. All three platforms support `.js`, `.cjs` and `.mjs` entry points when Node.js is on `PATH`. For a CLI installed with npm, look up the script in the `bin` field of its `package.json`. Relay does not run `.cmd` wrappers.

Only ACP accepts extra launch arguments. The field uses Qt's `QProcess::splitCommand` rules. Double-quote values that contain spaces. For example, `--acp --profile "work account"` passes three arguments. Relay runs the program directly, so the shell cannot expand variables, wildcards or pipes. Relay saves the arguments in application settings. Keep secrets out of this field.

## Permissions

All three programs run as the current user in the selected workspace folder and inherit the local environment. Choose programs you trust and check how the provider handles prompts, files and tool output.

- **Codex** starts with a read-only sandbox by default. You can switch to **Workspace write**. Relay requests `on-request` approval with a human reviewer and checks the directory and permission policy returned by the server before sending a prompt. Actions within the sandbox can run directly. Review the operation and duration before approving commands outside the sandbox, directory writes, network access or extra permissions. Ordinary command approvals apply once. Extra permissions last at most one turn. Directory access follows the session scope shown on the card. If operation details are missing, Relay allows only rejection. See the [Codex App Server guide](https://learn.chatgpt.com/docs/app-server).
- **Pi** in read-only mode exposes only `read,grep,find,ls` and disables extensions, skills, templates and project configuration that requires trust. Pi can still read files outside the workspace and store its own sessions. Enabling writes allows locally configured tools and extensions to run commands or change files outside the workspace. Relay provides no OS sandbox for Pi. It forwards extension confirmation prompts and cancels unsupported selection, input and editor requests. Built-in commands can run without prompting. The integration targets Pi 1.10 RPC and the `agent_settled` event. See `docs/rpc.md`, `docs/json.md` and `docs/rpc-extension-ui.md` in the Pi package.
- **ACP** programs manage file, command and network access. Relay requires explicit consent in the session before starting the program. Relay supplies no client filesystem or terminal interface and attaches no additional MCP servers. For [tool authorization requests](https://agentclientprotocol.com/protocol/v1/tool-calls), Relay offers one-time approval or rejection. If there is no one-time option, Relay disables approval. When tool input is missing, the approval text retains the full operation title and paths, including in copies and saved decisions. The external program may perform operations without consulting Relay.

## Session changes

Choose **View changes** in a conversation to open the latest patch the agent reported in that session. The preview is read-only. A later turn without a patch leaves the previous report available. The **Files** panel shows the current files on disk, which may have changed since the report. Agents still request permission for operations according to their own protocols.

Codex supplies a patch for the entire turn. A successful Pi `edit` can return `result.details.patch`. Completed ACP tools can return `diff` entries with paths and old and new text. Relay groups edits by file in the workspace and shows successive edits in order. Pi paths follow the tool's conventions for stripping a leading `@` and expanding `~/`. Relay treats those characters literally in ACP paths. If a tool supplies only a path or fails, the tool log remains available.

Pi and ACP previews use only the content returned by the tools. Relay aligns matching lines in small ACP edits and shows larger edits as a single replacement. Each preview reads at most 512 KiB or 6,000 lines. Relay keeps up to 4,194,304 UTF-16 code units of Pi or ACP patches per turn and shows a notice in the conversation if the limit is reached.

## Resuming and troubleshooting

Relay starts a separate process for each turn. It saves the conversation locally and uses the CLI's session ID to resume context on the next turn. Keep the CLI's own session files. For ACP, Relay prefers resume. If the program supports only loading, Relay ignores replayed messages to avoid duplicates. If it supports neither [resume nor load](https://agentclientprotocol.com/protocol/v1/session-setup), start a new session. Model selection follows the [ACP configuration protocol](https://agentclientprotocol.com/protocol/v1/session-config-options).

Startup has a 60-second timeout. Stopping a turn sends an interrupt request before terminating an unresponsive process. Standard output must be UTF-8 JSONL with a maximum of 32 MiB per message. Relay omits standard error from the transcript to limit unintended disclosure. If a process exits unexpectedly, check its version, arguments and sign-in status from a terminal in the workspace folder. Keep credentials and full logs out of public issues.

## Offline tests

After building the desktop preset, run `ctest --preset desktop -R '^agents$'`. The suite uses a temporary home directory, a standalone Qt fixture and synthetic messages to test arguments, resume, streaming, approvals, interruptions and failures. It runs without a real account, model or network connection.
