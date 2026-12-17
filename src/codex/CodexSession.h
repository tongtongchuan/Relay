#pragma once

#include "AppServerRpc.h"
#include "SessionState.h"
#include "transport/JsonLineProcess.h"
#include "TurnStream.h"

#include <QDeadlineTimer>
#include <QSet>
#include <QTimer>

#include <optional>

namespace relay {

// All methods run in the I/O thread. A new launch waits for the previous
// child to exit, even when multiple requests arrive during shutdown.
class CodexSession final : public QObject
{
    Q_OBJECT

public:
    explicit CodexSession(int timeoutMs);
    void execute(const Command &command);
    void shutdown();

signals:
    void approvalRaised(ConnectionInstance source, Issue notice, const ApprovalOrigin &origin);
    void stateChanged(const SessionState &state);
    void turnUpdated(const TurnUpdate &update);

private:
    using Phase = SessionState::Phase;
    using ThreadStatus = SessionState::ThreadStatus;
    void handle(const Connect &command);
    void handle(const OpenProject &command);
    void handle(const SendMessage &command);
    void handle(Shutdown) { shutdown(); }

    enum class UnsubscribeTarget { Unused, Previous };

    struct PendingStart {
        static constexpr qsizetype MaxClosedIds = 256;
        Chat activeSettings;
        QSet<QString> closedIds;
        bool overflowed = false;
    };

    class AccountReads
    {
    public:
        void begin();
        // Return true when the session should issue the next account/read.
        [[nodiscard]] bool updated(const QJsonValue &mode);
        [[nodiscard]] bool completed(const QJsonValue &confirmedMode);

    private:
        enum class Read { Idle, Initial, Refresh, CatchUp };
        Read m_last = Read::Idle;
        bool m_pending = false;
        QDeadlineTimer m_echoWindow;
        QJsonValue m_mode;
        std::optional<QJsonValue> m_queuedMode;
    };

    void setupProbe();
    void launch();
    void probeFinished(int code, QProcess::ExitStatus status);
    void initialize();
    void send(const QJsonObject &message, const std::optional<ApprovalOrigin> &denial);
    void accountUpdated(const QJsonValue &mode);
    void readAccount();
    void accountReceived(const QJsonObject &result);
    void threadSettingsUpdated(const QJsonObject &params);
    bool applyThreadSettings(const Chat &settings);
    void threadClosed(const QString &id);
    void threadReceived(quint64 request, const QJsonObject &result);
    void finishStart(quint64 request, Issue error = Issue::None);
    void unsubscribe(const QString &threadId, UnsubscribeTarget target);
    void diagnose(Diagnostic code, quint64 bytes = 0);
    void fail(Issue issue);
    void stop();
    void completeStop();

    const int m_timeoutMs;
    QProcess *m_probe = nullptr;
    QTimer m_timer{this};
    JsonLineProcess m_server{this};
    AppServerRpc m_rpc{this};
    TurnStream m_turn{m_rpc, this};
    SessionState m_state;
    QTimer m_diagnosticsTimer{this};
    AccountReads m_accountReads;
    bool m_requiresAuth = false;
    bool m_signedOutSinceRead = false;
    std::optional<PendingStart> m_pendingStart;
    QString m_override;
    ConnectionInstance m_requested;
    bool m_quitting = false;
};

} // namespace relay
