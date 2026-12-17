#include "WorkspaceModel.h"

#include <QCoreApplication>
#include <QDir>
#include <QEvent>

#include <atomic>
#include <utility>

namespace relay {

WorkspaceModel::WorkspaceModel(quint64 connectionId, QObject *parent) : QObject(parent)
{
    m_state.connection.id = connectionId;
    QCoreApplication::instance()->installEventFilter(this);
}

bool WorkspaceModel::eventFilter(QObject *object, QEvent *event)
{
    if (object == QCoreApplication::instance() && event->type() == QEvent::LanguageChange)
        emit changed();
    return false;
}

void WorkspaceModel::applyState(const SessionState &state)
{
    if (m_quitting || state.connection != m_state.connection)
        return;
    if (state.thread.localId != m_state.thread.localId) {
        resetTurn();
        if (state.thread.localId)
            m_messages.clear();
    }
    m_state = state;
    if (approvalDeclined() && !startingThread() && m_origin.threadId != threadId())
        setApproval(Issue::None);
    emit changed();
}

void WorkspaceModel::start(const QString &path)
{
    if (m_quitting)
        return;
    m_override = path;
    auto next = m_state.connection;
    ++next.generation;
    m_state = {};
    m_requestedStart = 0;
    resetTurn();
    setApproval(Issue::None);
    m_state.connection = next;
    m_state.phase = SessionState::Phase::Probing;
    m_state.executable = path;
    emit command(Connect{next, path}, QPrivateSignal{});
    emit changed();
}

QString WorkspaceModel::projectName() const
{
    const auto cwd = workingDirectory();
    if (cwd.isEmpty())
        return {};
    const auto name = QDir(cwd).dirName();
    return name.isEmpty() ? cwd : name;
}

void WorkspaceModel::startThread(const QString &path)
{
    if (!canOpenProject() || m_quitting)
        return;
    m_turnError = Issue::None;
    // Reserve the local chat ID before creation. The same token correlates
    // the start reply, including across connections and worker restarts.
    static std::atomic<quint64> nextChat = 0;
    m_requestedStart = ++nextChat;
    emit command(OpenProject{m_state.connection, m_requestedStart, path}, QPrivateSignal{});
    emit changed();
}

bool WorkspaceModel::sendMessage(const QString &text)
{
    const SendMessage message{m_state.connection, m_turnRequest + 1, m_state.thread,
                              m_state.accountRevision, text};
    if (checkSubmission(m_state, message, startingThread(), m_turnPhase) != Issue::None)
        return false;
    ++m_turnRequest;
    m_pendingText = text;
    m_turnPhase = TurnPhase::Sending;
    m_turnError = Issue::None;
    emit command(message, QPrivateSignal{});
    emit changed();
    return true;
}

void WorkspaceModel::applyTurnUpdate(const TurnUpdate &update)
{
    const auto &turn = update.turn;
    const TurnSource expected{m_state.connection, m_state.thread.localId, threadId(), m_turnRequest};
    if (!turnActive() || turn.source != expected)
        return;
    using Kind = TurnUpdate::Kind;
    if (sending()) {
        if (update.kind == Kind::Streaming || (update.kind == Kind::Accepted && turn.id.isEmpty()))
            return;
    } else {
        const auto &current = m_messages.turns().last();
        if (update.kind == Kind::Accepted || current.id != turn.id || current.revision >= turn.revision)
            return;
        m_messages.updateTurn(update);
    }
    switch (update.kind) {
    case Kind::Accepted:
        m_turnPhase = TurnPhase::Running;
        m_messages.beginTurn(m_pendingText, turn);
        if (m_earlyDenial.turnId == turn.id)
            setApproval(Issue::Declined, m_earlyDenial);
        m_earlyDenial = {};
        m_pendingText.clear();
        emit messageAccepted();
        break;
    case Kind::Streaming:
        return;
    case Kind::Finished:
    case Kind::Unconfirmed:
        resetTurn();
        m_turnError = update.error;
        if (update.kind == Kind::Unconfirmed)
            m_turnPhase = TurnPhase::Unconfirmed;
        break;
    }
    emit changed();
}

void WorkspaceModel::resetTurn()
{
    m_earlyDenial = {};
    m_pendingText.clear();
    m_turnPhase = TurnPhase::Idle;
    m_turnError = Issue::None;
}

void WorkspaceModel::setApproval(Issue notice, const ApprovalOrigin &origin)
{
    if (m_dismiss == Dismiss::Pressed)
        m_dismiss = Dismiss::Replaced;
    m_approval = notice;
    m_origin = origin;
}

void WorkspaceModel::showApproval(ConnectionInstance source, Issue notice, const ApprovalOrigin &origin)
{
    if (m_quitting || source != m_state.connection)
        return;
    // A failed write affects the whole connection. A successful denial for
    // an unrelated chat must not replace a notice in the selected one.
    if (notice == Issue::Declined) {
        if (origin.threadId.isEmpty() || (origin.threadId != threadId()
                                          && !(startingThread() && threadId().isEmpty())))
            return;
        if (!origin.turnId.isEmpty()) {
            // The reply has already been queued. Only its latest notice waits
            // for turn/start to bind the submission to a server turn.
            if (sending()) {
                m_earlyDenial = origin;
                return;
            }
            if (!m_messages.turns().isEmpty() && m_messages.turns().last().id != origin.turnId)
                return;
        }
    }
    m_earlyDenial = {};
    setApproval(notice, origin);
    emit changed();
}

bool WorkspaceModel::dismissApprovalNotice()
{
    if (std::exchange(m_dismiss, Dismiss::Idle) == Dismiss::Replaced || m_approval == Issue::None)
        return false;
    setApproval(Issue::None);
    emit changed();
    return true;
}

void WorkspaceModel::shutdown()
{
    if (std::exchange(m_quitting, true))
        return;
    resetTurn();
    setApproval(Issue::None);
    m_state.phase = SessionState::Phase::Idle;
    m_state.account = Account::Checking;
    m_state.thread = {};
    m_state.threadError = Issue::None;
    emit command(Shutdown{}, QPrivateSignal{});
    emit changed();
}

} // namespace relay
