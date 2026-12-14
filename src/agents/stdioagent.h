#pragma once

#include "agent.h"
#include "editpatches.h"
#include "transport/stdiotransport.h"
#include <QJsonObject>
#include <QQueue>
#include <QTimer>
#include <functional>

// Owns one protocol turn, including handshake deadlines, approvals and cancellation.
class StdioAgent : public Agent {
    Q_OBJECT
public:
    ~StdioAgent() override = default;
    void interrupt() final;
    void decide(bool accept) final;
    void retranslate() final;

protected:
    using Object = QJsonObject;
    using ApprovalCard = std::function<QVariantMap()>;
    StdioAgent(QString name, QString executable, QObject *parent);
    void launch(const Turn &input, const QStringList &arguments);
    void send(const Object &message) { transport.send(message); }
    void ready();
    void finish(const QString &error = {}, bool interrupted = false);
    void ask(const QJsonValue &id, ApprovalCard card, const Object &accept,
             const Object &decline, const Object &cancel);
    void resolved(const QJsonValue &id);
    bool running() const { return state == Running; }
    bool stopping() const { return state == Stopping; }

    Turn turn;
    EditPatches edits;
    void editsChanged();

private:
    virtual void connected() = 0;
    virtual void receive(const Object &message) = 0;
    virtual void reply(const QJsonValue &id, const Object &payload) = 0;
    virtual void cancel() = 0;
    void showNext();
    void publishEdits();
    void transportFailed(StdioTransport::Failure failure, const QString &detail);

    struct Approval {
        QJsonValue id;
        ApprovalCard render;
        Object accept, decline, cancel;
    };
    QQueue<Approval> approvals;

    enum State { Idle, Starting, Running, Stopping, Closing, Ended };
    State state = Idle;
    QString name;
    QString executable;
    StdioTransport transport;
    QTimer timeout;
    QTimer editTimer;
    bool reportedLimit = false;
    QString finalError;
    bool interrupted = false;
};
