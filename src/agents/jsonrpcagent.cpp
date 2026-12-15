#include "jsonrpcagent.h"
#include <QCoreApplication>

JsonRpcAgent::JsonRpcAgent(const QString &name, const QString &program, QObject *parent)
    : StdioAgent(name, program, parent), acp(name == "ACP") {}

JsonRpcAgent::Object JsonRpcAgent::clientInfo(const QString &name) {
    const auto version = QCoreApplication::applicationVersion();
    return {{"name", name}, {"title", "Relay"}, {"version", version.isEmpty() ? "0.0.0" : version}};
}

void JsonRpcAgent::post(Object message) {
    // Codex app-server omits the JSON-RPC version. ACP requires it.
    if (acp)
        message.insert("jsonrpc", "2.0");
    send(message);
}

void JsonRpcAgent::request(const QString &method, const Object &params) {
    pending.insert(++sequence, method);
    post({{"method", method}, {"id", sequence}, {"params", params}});
}

void JsonRpcAgent::notify(const QString &method, const Object &params) {
    post({{"method", method}, {"params", params}});
}

void JsonRpcAgent::reply(const QJsonValue &id, const Object &payload) {
    post({{"id", id}, {"result", payload}});
}

void JsonRpcAgent::receive(const Object &message) {
    const auto id = message["id"];
    const auto method = message["method"].toString();
    if (!method.isEmpty()) {
        const auto params = message["params"].toObject();
        if (id.isUndefined())
            notification(method, params);
        else
            serverRequest(method, id, params);
        return;
    }
    const auto operation = pending.take(id.toInt());
    if (operation.isEmpty())
        return;
    if (message.contains("error")) {
        const auto error = message["error"].toObject();
        if (acp && error["code"].toInt() == -32000)
            finish(tr("This ACP program requires authentication. Sign in to the program in your terminal and retry."));
        else
            finish(tr("%1 · %2").arg(operation, error["message"].toString(tr("Request failed"))));
    } else {
        result(operation, message["result"].toObject());
    }
}

void JsonRpcAgent::serverRequest(const QString &method, const QJsonValue &id, const Object &) {
    post({{"id", id}, {"error", Object{{"code", -32601}, {"message", "Method not found"}}}});
    emit activity({}, "info", tr("Unsupported request"), method, "declined");
}
