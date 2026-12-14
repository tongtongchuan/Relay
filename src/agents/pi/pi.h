#pragma once

#include "agents/stdioagent.h"

class Pi final : public StdioAgent {
    Q_OBJECT
public:
    Pi(const QString &program, QObject *parent);
    void start(const Turn &turn) override;

private:
    void connected() override;
    void cancel() override;
    void receive(const Object &message) override;
    void reply(const QJsonValue &id, const Object &payload) override;
    void response(const Object &message);
    void tool(const Object &message);
    void extensionUi(const Object &message);

    QHash<QString, Object> arguments;
    QString runError;
    QString messageId;
    int messageCount = 0;
    bool promptSent = false;
    bool aborted = false;
};
