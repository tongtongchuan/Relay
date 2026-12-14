#pragma once

#include "agents/jsonrpcagent.h"

class Acp final : public JsonRpcAgent {
    Q_OBJECT
public:
    Acp(const QString &program, QStringList args, QObject *parent);
    void start(const Turn &turn) override;

private:
    void connected() override;
    void cancel() override;
    void result(const QString &method, const Object &payload) override;
    void notification(const QString &method, const Object &params) override;
    void serverRequest(const QString &method, const QJsonValue &id, const Object &params) override;
    void chooseModel(const Object &payload);
    void prompt();
    void finishMessage();
    void updateTool(const Object &update);

    QStringList arguments;
    QString modelOption;
    QHash<QString, Object> tools;
    int messageCount = 0;
    QString streamId;
    QString streamedText;
};
