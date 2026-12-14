#pragma once

#include "agents/agent.h"
#include "models/messages.h"
#include <QTimer>
#include <optional>

// Owns all live turns. Only the foreground conversation has a message model.
class Conversations final : public QObject {
    Q_OBJECT
public:
    explicit Conversations(Store &store);
    ~Conversations() override;

    Messages *messages() { return &timeline; }
    void select(qint64 session, qint64 match = 0, int offset = 0);
    bool busy(qint64 id) const { return runs.contains(id); }
    bool stopping(qint64 id) const { return runs.value(id).stopping; }
    bool saving(qint64 id) const {
        const auto it = runs.constFind(id);
        return it != runs.cend() && it->writes.success.has_value();
    }
    bool anyRunning() const { return !runs.isEmpty(); }
    QVariantMap approval(qint64 id) const;
    quint64 approvalRevision(qint64 session) const;
    bool start(Agent *adapter, const Turn &turn);
    void decide(bool accepted);
    void stop();
    void stopAll();
    void retranslate();

signals:
    void changed(qint64 session);
    void patchChanged(qint64 session, const QString &patch);
    void finished(qint64 session);

private:
    struct Run {
        Agent *adapter = nullptr;
        QVariantMap approval;
        quint64 approvalRevision = 0;
        QHash<QString, int> index;
        QList<Message> items;
        QSet<int> dirty;
        TurnChanges writes;
        bool retrying = false;
        std::optional<QString> pendingPatch;
        bool stopping = false;
    };
    void attach(Agent *adapter);
    void append(qint64 session, const Message &message);
    void update(qint64 session, const QString &id, const QString &kind, const QString &body,
                const QString &details, const QString &state, bool delta = false);
    void flush();
    void persist(qint64 session, bool force = false);
    void retry();
    void savePatches();
    void complete(qint64 session, const QString &error, bool stopped);

    Store &store;
    Messages timeline;
    QHash<qint64, Run> runs;
    qint64 active = 0;
    quint64 nextApproval = 0;
    QTimer updateTimer;
    QTimer patchTimer;
    QTimer retryTimer;
};
