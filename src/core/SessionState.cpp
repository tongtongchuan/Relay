#include "SessionState.h"

namespace relay {

quint64 Diagnostics::record(Diagnostic code, quint64 bytes)
{
    if (code == Diagnostic::Stderr)
        stderrBytes += bytes;
    for (auto &entry : entries)
        if (entry.code == code)
            return ++entry.count;
    entries.append({code, 1});
    return 1;
}

Actions SessionState::actions(bool starting, TurnPhase turn) const
{
    using enum ComposerState;
    if (phase != Phase::Ready)
        return {phase == Phase::Idle ? Offline : Connecting, false};
    if (starting)
        return {Starting, false};
    if (turn == TurnPhase::Sending)
        return {Sending, false};
    if (turn == TurnPhase::Running)
        return {Running, false};
    if (account == Account::Checking)
        return {CheckingAccount, true};
    if (!accountReady)
        return {SignIn, true};
    if (thread.id.isEmpty())
        return {ChooseProject, true};
    if (turn == TurnPhase::Unconfirmed || threadStatus == ThreadStatus::ConflictingSettings)
        return {NewChatRequired, true};
    return {Ready, true};
}

Issue checkSubmission(const SessionState &state, const SendMessage &message,
                      bool starting, TurnPhase turn)
{
    if (message.connection != state.connection || !state.actions(starting, turn).canSend()
        || state.thread.id != message.target.id || message.text.size() > MaxMessageLength
        || message.text.trimmed().isEmpty())
        return Issue::ChatUnavailable;
    if (state.accountRevision != message.accountRevision)
        return Issue::AccountChanged;
    if (state.thread != message.target)
        return Issue::TargetChanged;
    return Issue::None;
}

} // namespace relay
