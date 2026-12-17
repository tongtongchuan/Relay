#include "WorkspaceModel.h"
#include "Approval.h"

namespace relay {

QString WorkspaceModel::account() const
{
    switch (m_state.account) {
    case Account::Checking: return {};
    case Account::SignedOut: return tr("Signed out");
    case Account::NotRequired: return tr("OpenAI sign-in not required");
    case Account::ChatGPT: return tr("ChatGPT");
    case Account::ApiKey: return tr("API key");
    case Account::Bedrock: return tr("Amazon Bedrock");
    case Account::Google: return tr("Google Cloud");
    case Account::Unknown: return tr("Unknown account type");
    }
    Q_UNREACHABLE();
}

QString WorkspaceModel::modelName() const
{
    if (m_state.thread.id.isEmpty())
        return {};
    return m_state.thread.modelName.value_or(tr("Unknown model"));
}

QString WorkspaceModel::composerStatus() const
{
    switch (actions().composer) {
    case ComposerState::Offline: return tr("Codex is not connected");
    case ComposerState::Connecting: return tr("Connecting to Codex…");
    case ComposerState::Sending: return tr("Sending…");
    case ComposerState::Running: return tr("Codex is responding…");
    case ComposerState::Starting: return tr("Starting chat…");
    case ComposerState::CheckingAccount: return tr("Checking Codex account…");
    case ComposerState::SignIn: return tr("%1 · Sign in with Codex").arg(account());
    case ComposerState::ChooseProject: return tr("Choose a project · %1").arg(account());
    case ComposerState::NewChatRequired: return tr("Open a new chat to continue");
    case ComposerState::Ready: return tr("Read-only · %1 / %2").arg(modelProvider(), modelName());
    }
    Q_UNREACHABLE();
}

QString WorkspaceModel::workspaceIssue() const
{
    return m_turnError != Issue::None ? turnError() : threadError();
}

bool WorkspaceModel::noticeError() const
{
    return approvalNotSent() || m_turnError != Issue::None
        || (!startingThread() && m_state.threadError != Issue::None);
}

QString WorkspaceModel::connectionIssue() const
{
    QStringList details{error(), protocolWarning()};
    if (configWarning())
        details.append(tr("Codex reported a configuration warning. Check the CLI settings."));
    details.removeAll({});
    return details.join('\n');
}

QString WorkspaceModel::protocolWarning() const
{
    QStringList lines;
    for (const auto &entry : m_state.diagnostics.entries) {
        switch (entry.code) {
        case Diagnostic::InvalidJson: lines.append(tr("Skipped invalid JSON from Codex.")); break;
        case Diagnostic::Oversized: lines.append(tr("Skipped a Codex message over 16 MiB.")); break;
        case Diagnostic::Truncated: lines.append(tr("Discarded an incomplete final line from Codex.")); break;
        case Diagnostic::InvalidRpc: lines.append(tr("Skipped an invalid RPC message from Codex.")); break;
        case Diagnostic::InvalidTurn: lines.append(tr("Skipped invalid turn data from Codex.")); break;
        case Diagnostic::InvalidThreadSettings: lines.append(tr("Skipped invalid chat settings from Codex.")); break;
        case Diagnostic::UnsubscribeUnused: lines.append(tr("Codex didn't confirm leaving the unused chat.")); break;
        case Diagnostic::UnsubscribePrevious: lines.append(tr("Codex didn't confirm leaving the previous chat.")); break;
        case Diagnostic::Stderr:
        case Diagnostic::UnknownItem:
            break;
        }
    }
    return lines.join('\n');
}

QString WorkspaceModel::describe(Issue issue) const
{
    using enum Issue;
    switch (issue) {
    case None: return {};
    case StartupTimeout: return tr("Codex timed out during startup.");
    case Communication: return tr("Could not communicate with the Codex app server.");
    case Crashed: return tr("The Codex app server crashed.");
    case Exited: return tr("The Codex app server exited unexpectedly (code %1).").arg(m_state.exitCode);
    case ApprovalLimit: return tr("Relay reached the limit of %1 approval IDs and disconnected. Reconnect to continue.").arg(MaxApprovalRecords);
    case DenialNotSent: return tr("The denial was not sent to Codex. Relay disconnected.");
    case WriteFailed: return tr("Could not write to the Codex app server.");
    case ProbeOutput: return tr("Unexpected output from the Codex version check.");
    case ProbeFailed: return tr("Could not run the selected executable.");
    case NotFound: return tr("Codex was not found. Choose the Codex executable.");
    case NotExecutable: return tr("The selected file is missing or is not executable.");
    case BadVersion: return tr("Could not identify the Codex CLI version. Check the selected file.");
    case StillRunning: return tr("The previous Codex process is still running.");
    case MissingHome: return tr("Codex did not report its data directory. Check the CLI version.");
    case InvalidAccount: return tr("Codex returned an invalid account status.");
    case InitializeTimeout: return tr("Codex did not respond to initialize in time.");
    case InitializeRejected: return tr("Codex rejected initialize. Check the CLI version and configuration.");
    case AccountTimeout: return tr("Codex did not respond to account/read in time.");
    case AccountRejected: return tr("Codex rejected account/read. Check the CLI version and configuration.");
    case UnreadableFolder: return tr("Can't open that folder. Choose a readable local folder.");
    case StartTimeout: return tr("Codex didn't confirm the new chat in time. Check Codex before retrying.");
    case StartRejected: return tr("Codex couldn't start a chat. Check the folder and Codex settings.");
    case ConflictingSettings: return tr("Codex reported conflicting settings for this chat. Open a new chat to continue.");
    case Closed: return tr("Codex closed this chat. Choose a folder to start again.");
    case ClosedDuringStart: return tr("Codex closed the new chat before it was ready. Try opening the folder again.");
    case UnverifiedStart: return tr("Codex reported too many closed chats. Check Codex before retrying.");
    case IncompleteStart: return tr("Codex returned incomplete chat details. Check the CLI version.");
    case ReusedId: return tr("Codex reused the current chat ID. Relay couldn't switch chats.");
    case ChatUnavailable: return tr("Chat unavailable. Your message was not sent.");
    case AccountChanged: return tr("Your message was not sent. Check your Codex account and try again.");
    case TargetChanged: return tr("Your message was not sent. Check the folder, provider and model.");
    case SendTimeout: return tr("Send not confirmed. Check Codex before opening a new chat.");
    case SendRejected: return tr("Codex rejected the message. Check your account and try again.");
    case InvalidTurn: return tr("Codex returned invalid turn details. Check Codex before opening a new chat.");
    case EarlyLimit: return tr("Too much output before send confirmation. Check Codex before opening a new chat.");
    case TextLimit: return tr("Reply too long to display. Open a new chat to continue.");
    case ItemLimit: return tr("Too many reply items. Open a new chat to continue.");
    case ConflictingFailure: return tr("Codex reported conflicting results. This reply may have failed.");
    case ConflictingInterruption: return tr("Codex reported conflicting results. This reply may have been interrupted.");
    case Failed: return tr("Codex could not complete the reply. Check your connection and account.");
    case Interrupted: return tr("Codex interrupted this reply.");
    case Declined: return tr("Relay declined a request from Codex. Approvals are unavailable.");
    }
    Q_UNREACHABLE();
}

} // namespace relay
