#include <QCoreApplication>
#include <QDir>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QThread>
#include <iostream>

using Object = QJsonObject;

static Object receive() {
    std::string line;
    if (!std::getline(std::cin, line))
        std::exit(2);
    return QJsonDocument::fromJson(QByteArray::fromStdString(line)).object();
}

static void sendMessage(const Object &message) {
    std::cout << QJsonDocument(message).toJson(QJsonDocument::Compact).toStdString() << std::endl;
}

static void event(const QString &name, Object params) {
    params["threadId"] = "t1";
    params["turnId"] = "r1";
    sendMessage({{"method", name}, {"params", params}});
}

static int acpLocation() {
    auto respond = [](const Object &request, const Object &result) {
        sendMessage({{"jsonrpc", "2.0"}, {"id", request["id"]}, {"result", result}});
    };
    respond(receive(), {{"protocolVersion", 1}, {"agentCapabilities", Object{}}});
    respond(receive(), {{"sessionId", "acp-test"}});
    const auto prompt = receive();
    Object tool{{"toolCallId", "edit"}, {"title", QString(300, u'x') + " final instruction"},
                {"locations", QJsonArray{Object{{"path", "src/示例.txt"}}}}};
    if (prompt["params"]["prompt"][0]["text"] == "blank")
        tool["rawInput"] = " \n\t ";
    const QJsonArray options{Object{{"kind", "allow_once"}, {"optionId", "once"}},
                             Object{{"kind", "reject_once"}, {"optionId", "deny"}}};
    const Object params{{"sessionId", "acp-test"}, {"toolCall", tool}, {"options", options}};
    sendMessage({{"jsonrpc", "2.0"}, {"method", "session/request_permission"}, {"id", 42}, {"params", params}});
    const auto reply = receive();
    if (reply["result"]["outcome"]["optionId"] != "deny")
        return 15;
    respond(prompt, {{"stopReason", "end_turn"}});
    return 0;
}

static int piConfirmations() {
    const auto state = receive();
    sendMessage({{"type", "response"}, {"id", state["id"]}, {"command", "get_state"},
                 {"success", true}, {"data", Object{{"sessionId", "pi-test"}}}});
    const auto prompt = receive();
    sendMessage({{"type", "response"}, {"id", prompt["id"]}, {"command", "prompt"}, {"success", true}});
    // Identical prompts must still be independently authorized.
    for (int i = 1; i <= 2; ++i)
        sendMessage({{"type", "extension_ui_request"}, {"id", QString::number(i)}, {"method", "confirm"},
                     {"message", "Same action"}, {"timeout", i == 1 ? 1200 : 0}});
    const auto response = receive();
    if (response["type"] != "extension_ui_response" || response["id"] != "2"
        || response["confirmed"] != (prompt["message"] == "approve"))
        return 13;
    sendMessage({{"type", "agent_end"}});
    return 0;
}

// Mimic a stdio server on each host without shell scripts, credentials or network.
int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    if (app.arguments().value(1) == "--print") {
        std::cout << app.arguments().mid(2).join('|').toStdString() << std::endl;
        return 0;
    }
    if (app.arguments().value(1) == "--pause") {
        QThread::sleep(10);
        return 0;
    }
    if (app.arguments().value(1) == "--acp-location")
        return acpLocation();
    if (app.arguments().mid(1) == QStringList{"--mode", "rpc"})
        return piConfirmations();
    if (app.arguments().mid(1) != QStringList{"app-server", "--listen", "stdio://"})
        return 3;
    const auto hello = receive();
    if (hello["method"] != "initialize" || !hello["params"].toObject().contains("clientInfo"))
        return 4;
    sendMessage({{"id", hello["id"]}, {"result", Object{}}});
    if (receive()["method"] != "initialized")
        return 5;
    const auto thread = receive();
    const auto params = thread["params"].toObject();
    const bool resume = thread["method"] == "thread/resume";
    if ((resume && params["threadId"] != "t1") || (!resume && thread["method"] != "thread/start")
        || params["approvalPolicy"] != "on-request" || QDir(params["cwd"].toString()) != QDir::current())
        return 6;
    if (params["model"] == "invalid") {
        sendMessage({{"id", thread["id"]}, {"error", Object{{"message", "model unavailable"}}}});
        return 0;
    }
    sendMessage({{"id", thread["id"]}, {"result", Object{{"thread", Object{{"id", "t1"}}}}}});
    const auto start = receive();
    const auto data = start["params"].toObject();
    if (start["method"] != "turn/start" || data["threadId"] != "t1")
        return 7;
    const auto prompt = data["input"].toArray().first().toObject()["text"].toString();
    if ((resume && params["sandbox"] != "workspace-write") || (!resume && params["sandbox"] != "read-only"))
        return 8;
    auto turn = Object{{"id", "r1"}, {"status", "inProgress"}};
    sendMessage({{"id", start["id"]}, {"result", Object{{"turn", turn}}}});
    event("turn/started", {{"turn", turn}});
    if (prompt == "hello") {
        event("item/completed", {{"item", Object{{"id", "m1"}, {"type", "agentMessage"}, {"text", "Hello!"}}}});
        turn["status"] = "completed";
    } else if (prompt == "wait") {
        event("item/started", {{"item", Object{{"id", "cmd"}, {"type", "commandExecution"}, {"command", "wait"}}}});
        if (receive()["method"] != "turn/interrupt")
            return 9;
        turn["status"] = "interrupted";
    } else if (prompt == "invalid-json") {
        std::cout << "malformed" << std::endl;
        return 0;
    } else if (prompt == "approve" || prompt == "decline") {
        const Object request{{"threadId", "t1"}, {"turnId", "r1"}, {"command", "Same action"}};
        for (int id : {1, 2})
            sendMessage({{"method", "item/commandExecution/requestApproval"}, {"id", id}, {"params", request}});
        QThread::msleep(1200);
        event("serverRequest/resolved", {{"requestId", 1}});
        const auto reply = receive();
        if (reply["id"].toInt() != 2 || reply["result"].toObject()["decision"] !=
            (prompt == "approve" ? "accept" : "decline"))
            return 14;
        turn["status"] = "completed";
    } else if (prompt == "switch-language") {
        // The test releases the second delta by answering this request after the locale switch.
        event("item/agentMessage/delta", {{"itemId", "m1"}, {"delta", "答"}});
        const Object request{{"threadId", "t1"}, {"turnId", "r1"}, {"command", "fixture test"}};
        sendMessage({{"method", "item/commandExecution/requestApproval"}, {"id", 1}, {"params", request}});
        const auto reply = receive();
        if (reply["id"].toInt() != 1 || reply["result"]["decision"] != "decline")
            return 16;
        event("item/agentMessage/delta", {{"itemId", "m1"}, {"delta", "复"}});
        // No final text replacement. The displayed answer must come from both deltas.
        turn["status"] = "completed";
    } else if (prompt == "stream" || prompt == "resume") {
        if (resume != (prompt == "resume"))
            return 10;
        sendMessage({{"method", "item/agentMessage/delta"},
                     {"params", Object{{"threadId", "other"}, {"delta", "wrong session"}}}});
        const auto delta = QJsonDocument(Object{{"method", "item/agentMessage/delta"},
            {"params", Object{{"threadId", "t1"}, {"turnId", "r1"}, {"itemId", "m1"}, {"delta", "答"}}}})
                               .toJson(QJsonDocument::Compact);
        const auto cut = delta.indexOf("答") + 1;
        std::cout << delta.left(cut).toStdString() << std::flush;
        QThread::msleep(8);
        std::cout << delta.mid(cut).toStdString() << "\r\n" << std::flush;
        event("item/agentMessage/delta", {{"itemId", "m1"}, {"delta", "复"}});
        event("item/completed", {{"item", Object{{"id", "m1"}, {"type", "agentMessage"}, {"text", "答复"}}}});
        Object cmd{{"id", "cmd"}, {"type", "commandExecution"}, {"command", "fixture test"}};
        event("item/started", {{"item", cmd}});
        const Object request{{"threadId", "t1"}, {"turnId", "r1"}, {"itemId", "cmd"}, {"command", "fixture test"}};
        sendMessage({{"method", "item/commandExecution/requestApproval"}, {"id", "req"}, {"params", request}});
        sendMessage({{"method", "item/commandExecution/requestApproval"}, {"id", 3}, {"params", request}});
        event("serverRequest/resolved", {{"requestId", 3}});
        sendMessage({{"method", "item/fileChange/requestApproval"}, {"id", 4}, {"params", request}});
        const auto first = receive(), second = receive();
        if (first["id"] != "req" || first["result"].toObject()["decision"] != "accept"
            || second["id"].toInt() != 4 || second["result"].toObject()["decision"] != "decline")
            return 11;
        cmd.insert("aggregatedOutput", "passed");
        cmd.insert("status", "completed");
        event("item/completed", {{"item", cmd}});
        event("turn/diff/updated", {{"diff", "diff --git a/test b/test\n@@ -0,0 +1 @@\n+ok\n"}});
        turn["status"] = "completed";
    } else {
        return 12;
    }
    event("turn/completed", {{"turn", turn}});
    return 0;
}
