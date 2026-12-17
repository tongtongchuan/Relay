#pragma once

#include "AppServerRpc.h"
#include "Turn.h"

#include <QTimer>

namespace relay {

// The worker handles RPC timing. Turn owns attribution and reconciliation.
class TurnStream final : public QObject
{
    Q_OBJECT

public:
    explicit TurnStream(AppServerRpc &rpc, QObject *parent = nullptr);
    bool active() const { return m_turn.active(); }
    TurnPhase phase() const { return m_turn.phase(); }
    void start(const TurnSource &source, const QString &text, int timeoutMs);
    void reset();

signals:
    void updated(const TurnUpdate &update);
    void invalidMessage();
    void unknownItem();

private:
    void receive(const QString &method, const QJsonObject &params);
    void snapshot(const TurnSource &source, const QJsonObject &object, const QString &method);

    AppServerRpc &m_rpc;
    Turn m_turn{this};
    QTimer m_flush{this};
};

} // namespace relay
