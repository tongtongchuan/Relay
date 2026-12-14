#pragma once

#include "agents/jsonrpcagent.h"

class Codex final : public JsonRpcAgent {
    Q_OBJECT
public:
    explicit Codex(QString executable, QObject *parent = nullptr);
    void start(const Turn &turn) override;

private:
    void connected() override;
    void cancel() override;
    void result(const QString &method, const Object &payload) override;
    void notification(const QString &method, const Object &params) override;
    void serverRequest(const QString &method, const QJsonValue &id, const Object &params) override;
    void itemChanged(const Object &item, bool done);

    QString turnId;
    bool sentPrompt = false;
    QHash<QString, QString> changePaths;
    QHash<QString, QString> commands;
    QHash<QString, QString> output;
};
