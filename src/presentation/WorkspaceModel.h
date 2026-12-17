#pragma once

#include "Approval.h"
#include "MessageModel.h"
#include "SessionState.h"

namespace relay {

class WorkspaceModel : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool connecting READ connecting NOTIFY changed)
    Q_PROPERTY(bool connected READ connected NOTIFY changed)
    Q_PROPERTY(bool automatic READ automatic NOTIFY changed)
    Q_PROPERTY(QString executable READ executable NOTIFY changed)
    Q_PROPERTY(QString version READ version NOTIFY changed)
    Q_PROPERTY(QString codexHome READ codexHome NOTIFY changed)
    Q_PROPERTY(QString account READ account NOTIFY changed)
    Q_PROPERTY(QString connectionIssue READ connectionIssue NOTIFY changed)
    Q_PROPERTY(bool startingThread READ startingThread NOTIFY changed)
    Q_PROPERTY(QString workingDirectory READ workingDirectory NOTIFY changed)
    Q_PROPERTY(QString projectName READ projectName NOTIFY changed)
    Q_PROPERTY(QString modelProvider READ modelProvider NOTIFY changed)
    Q_PROPERTY(QString modelName READ modelName NOTIFY changed)
    Q_PROPERTY(QAbstractItemModel *messages READ messages CONSTANT)
    Q_PROPERTY(QString composerStatus READ composerStatus NOTIFY changed)
    Q_PROPERTY(bool canOpenProject READ canOpenProject NOTIFY changed)
    Q_PROPERTY(bool canSend READ canSend NOTIFY changed)
    Q_PROPERTY(bool sending READ sending NOTIFY changed)
    Q_PROPERTY(int maxMessageLength READ maxMessageLength CONSTANT)
    Q_PROPERTY(QString workspaceIssue READ workspaceIssue NOTIFY changed)
    Q_PROPERTY(QString approvalText READ approvalText NOTIFY changed)
    Q_PROPERTY(bool noticeError READ noticeError NOTIFY changed)

public:
    explicit WorkspaceModel(quint64 connectionId, QObject *parent = nullptr);

    void applyState(const SessionState &state);
    void applyTurnUpdate(const TurnUpdate &update);
    void showApproval(ConnectionInstance source, Issue notice, const ApprovalOrigin &origin);

    // Only C++ supplies paths from the private picker or saved settings.
    void start(const QString &path = {});
    void startThread(const QString &path);
    void shutdown();
    Q_INVOKABLE bool sendMessage(const QString &text);
    Q_INVOKABLE void retry() { start(m_override); }
    Q_INVOKABLE void useAutomatic() { start(); }
    Q_INVOKABLE void pressDismiss() { m_dismiss = Dismiss::Pressed; }
    Q_INVOKABLE void cancelDismiss() { m_dismiss = Dismiss::Idle; }
    Q_INVOKABLE bool dismissApprovalNotice();

    bool connecting() const { return m_state.phase != SessionState::Phase::Idle && !connected(); }
    bool connected() const { return m_state.phase == SessionState::Phase::Ready; }
    bool automatic() const { return m_override.isEmpty(); }
    QString executable() const { return m_state.executable; }
    QString version() const { return m_state.version; }
    QString codexHome() const { return m_state.home; }
    QString account() const;
    QString error() const { return describe(m_state.error); }
    QString protocolWarning() const;
    QString connectionIssue() const;
    const Diagnostics &diagnostics() const { return m_state.diagnostics; }
    bool configWarning() const { return m_state.configWarning; }
    quint64 generation() const { return m_state.connection.generation; }
    bool startingThread() const { return connected() && m_requestedStart != m_state.completedStart; }
    QString workingDirectory() const { return m_state.thread.cwd; }
    QString projectName() const;
    QString threadId() const { return m_state.thread.id; }
    QString modelProvider() const { return m_state.thread.modelProvider; }
    QString modelName() const;
    QString threadError() const { return startingThread() ? QString{} : describe(m_state.threadError); }
    QAbstractItemModel *messages() { return &m_messages; }
    bool accountReady() const { return connected() && m_state.accountReady; }
    bool canSend() const { return actions().canSend(); }
    bool canOpenProject() const { return actions().canOpenProject; }
    bool sending() const { return m_turnPhase == TurnPhase::Sending; }
    bool turnActive() const { return sending() || m_turnPhase == TurnPhase::Running; }
    QString turnError() const { return describe(m_turnError); }
    QString composerStatus() const;
    static constexpr int maxMessageLength() { return MaxMessageLength; }
    bool approvalDeclined() const { return m_approval == Issue::Declined; }
    bool approvalNotSent() const { return m_approval != Issue::None && !approvalDeclined(); }
    QString approvalText() const { return describe(m_approval); }
    QString workspaceIssue() const;
    bool noticeError() const;

signals:
    void changed();
    void messageAccepted();
    void chooseExecutable();
    void chooseFolder();
    void stopped();
    void command(const Command &command, QPrivateSignal);

protected:
    bool quitting() const { return m_quitting; }
    bool eventFilter(QObject *object, QEvent *event) override;

private:
    enum class Dismiss { Idle, Pressed, Replaced };
    Actions actions() const { return m_state.actions(startingThread(), m_turnPhase); }
    void resetTurn();
    QString describe(Issue issue) const;
    void setApproval(Issue notice, const ApprovalOrigin &origin = {});

    SessionState m_state;
    quint64 m_requestedStart = 0;
    MessageModel m_messages{this};
    quint64 m_turnRequest = 0;
    QString m_pendingText;
    Issue m_turnError = Issue::None;
    Issue m_approval = Issue::None;
    ApprovalOrigin m_origin;
    ApprovalOrigin m_earlyDenial;
    Dismiss m_dismiss = Dismiss::Idle;
    TurnPhase m_turnPhase = TurnPhase::Idle;
    QString m_override;
    bool m_quitting = false;
};

} // namespace relay
