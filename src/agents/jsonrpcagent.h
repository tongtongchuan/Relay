#pragma once

#include "stdioagent.h"

// Codex and ACP both multiplex responses, notifications and server requests on one stream.
class JsonRpcAgent : public StdioAgent {
    Q_OBJECT
protected:
    JsonRpcAgent(const QString &name, const QString &program, QObject *parent);
    static Object clientInfo(const QString &name);
    void request(const QString &method, const Object &params);
    void notify(const QString &method, const Object &params);
    void reply(const QJsonValue &id, const Object &payload) final;

    virtual void serverRequest(const QString &method, const QJsonValue &id, const Object &params);

private:
    virtual void result(const QString &method, const Object &payload) = 0;
    virtual void notification(const QString &method, const Object &params) = 0;
    void receive(const Object &message) final;
    void post(Object message);
    QHash<int, QString> pending;
    int sequence = 0;
    const bool acp;
};
