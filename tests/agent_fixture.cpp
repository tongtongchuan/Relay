#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QThread>
#include <iostream>

// Contract fixture. Only JSONL, argv, environment and cwd cross the process boundary.
using Object = QJsonObject;
using Array = QJsonArray;
#define EXPECT(condition) do { if (!(condition)) std::exit(__LINE__ % 250 + 1); } while (false)

static Object readMessage() {
    std::string line;
    EXPECT(std::getline(std::cin, line));
    auto doc = QJsonDocument::fromJson(QByteArray::fromStdString(line));
    EXPECT(doc.isObject());
    return doc.object();
}

static void writeMessage(const Object &message, bool newline = true) {
    std::cout << QJsonDocument(message).toJson(QJsonDocument::Compact).toStdString();
    if (newline)
        std::cout << '\n';
    std::cout << std::flush;
}

static Object rpc(const QString &method, bool acp = true) {
    const auto message = readMessage();
    EXPECT(message["method"] == method);
    EXPECT(acp ? message["jsonrpc"] == "2.0" : !message.contains("jsonrpc"));
    return message;
}

static void reply(const Object &request, const Object &result) {
    Object message{{"id", request["id"]}, {"result", result}};
    if (request.contains("jsonrpc"))
        message.insert("jsonrpc", "2.0");
    writeMessage(message);
}

static void recordCancel(const QString &name) {
    QFile marker(name);
    EXPECT(marker.open(QIODevice::WriteOnly));
}

static void pi(const QString &mode, const QStringList &args) {
    QStringList expected{"--mode", "rpc"};
    if (mode != "pi-extension" && mode != "pi-translate" && mode != "pi-edit")
        expected << "--no-approve" << "--no-extensions" << "--no-skills" << "--no-prompt-templates"
                 << "--tools" << "read,grep,find,ls";
    if (mode == "pi-resume" || mode == "pi-mismatch")
        expected << "--session" << "pi-thread";
    if (mode == "pi-resume")
        expected << "--model" << "custom/model" << "--thinking" << "high";
    EXPECT(args == expected);
    const auto hello = readMessage();
    EXPECT(hello["type"] == "get_state");
    const auto session = mode == "pi-mismatch" ? "other" : "pi-thread";
    Object data{{"sessionId", session}, {"model", Object{{"id", "model"}}}};
    if (mode == "pi-no-model")
        data["model"] = Object{{"id", "unknown"}};
    writeMessage({{"type", "response"}, {"id", hello["id"]}, {"command", "get_state"},
                  {"success", true}, {"data", data}});
    const auto prompt = readMessage();
    EXPECT(prompt["type"] == "prompt" && prompt["message"] == "hello\n世界");
    if (mode == "pi-failed") {
        writeMessage({{"type", "response"}, {"id", prompt["id"]}, {"command", "prompt"},
                      {"success", false}, {"error", "test rejection"}});
        return;
    }
    if (mode == "pi-legacy")
        writeMessage({{"type", "agent_start"}});
    else
        writeMessage({{"type", "response"}, {"id", prompt["id"]}, {"command", "prompt"}, {"success", true},
                      {"data", Object{{"disposition", mode == "pi-handled" ? "handled" : "started"}}}});
    if (mode == "pi-handled")
        return;
    if (mode == "pi-edit") {
        auto edit = [](const QString &id, const QString &path, const QString &body, bool failed = false) {
            writeMessage({{"type", "tool_execution_start"}, {"toolCallId", id}, {"toolName", "edit"},
                          {"args", Object{{"path", path}}}});
            const auto patch = "--- " + path + "\n+++ " + path + "\n" + body;
            const Object details{{"patch", patch}, {"diff", "17 display-only"}};
            writeMessage({{"type", "tool_execution_end"}, {"toolCallId", id}, {"toolName", "edit"},
                          {"isError", failed}, {"result", Object{{"details", details}}}});
        };
        edit("one", "a/文 件.txt", "@@ -13,1 +13,1 @@\n-old\n+new\n");
        edit("two", QDir::current().filePath("second"), "@@ -1 +1 @@\n-x\n+y\n");
        edit("three", "a/文 件.txt", "@@ -41 +41 @@\n-tail\n+last\n");
        edit("failed", "failed", "@@ -1 +1 @@\n-error\n+wrong\n", true);
        edit("huge", "large.txt", "@@ -0,0 +1,12000 @@\n" + QString("+long\n").repeated(12000));
        writeMessage({{"type", "agent_settled"}, {"aborted", false}});
        return;
    }
    if (mode == "pi-translate") {
        writeMessage({{"type", "extension_ui_request"}, {"id", "first"}, {"method", "confirm"},
                      {"title", "Confirm"}, {"message", "Allow once"}});
        writeMessage({{"type", "extension_ui_request"}, {"id", "second"}, {"method", "confirm"},
                      {"message", "Allow command?"}});
        writeMessage({{"type", "message_update"},
                      {"assistantMessageEvent", Object{{"type", "text_delta"}, {"delta", "queued"}}}});
        const auto first = readMessage();
        const auto second = readMessage();
        EXPECT(first["id"] == "first" && first["confirmed"].toBool());
        EXPECT(second["id"] == "second" && second["confirmed"] == false);
        writeMessage({{"type", "agent_settled"}, {"aborted", false}});
        return;
    }
    if (mode == "pi-extension") {
        writeMessage({{"type", "extension_ui_request"}, {"id", "select"}, {"method", "select"}});
        const auto selection = readMessage();
        EXPECT(selection["id"] == "select" && selection["cancelled"].toBool());
        writeMessage({{"type", "extension_ui_request"}, {"id", "confirm"}, {"method", "confirm"},
                      {"title", "Fixture"}, {"message", "Proceed?"}});
        const auto confirmation = readMessage();
        EXPECT(confirmation["id"] == "confirm" && confirmation["confirmed"].toBool());
    }
    writeMessage({{"type", "tool_execution_start"}, {"toolCallId", "tool1"}, {"toolName", "read"},
                  {"args", Object{{"path", "README.md"}}}});
    if (mode == "pi-abort") {
        EXPECT(readMessage().value("type") == "abort");
        recordCancel("Pi");
        writeMessage({{"type", "agent_settled"}, {"aborted", true}});
        return;
    }
    const Array content{Object{{"type", "text"}, {"text", "test output"}}};
    writeMessage({{"type", "tool_execution_end"}, {"toolCallId", "tool1"}, {"toolName", "read"},
                  {"result", Object{{"content", content}}}});
    writeMessage({{"type", "message_end"}, {"message", Object{{"role", "assistant"}, {"stopReason", "error"},
                                                                {"errorMessage", "retry later"}}}});
    writeMessage({{"type", "agent_end"}, {"willRetry", true}});
    if (mode == "pi-error") {
        writeMessage({{"type", "agent_settled"}, {"aborted", false}});
        return;
    }
    writeMessage({{"type", "auto_retry_start"}, {"attempt", 1}});
    writeMessage({{"type", "message_start"}, {"message", Object{{"role", "assistant"}}}});
    for (const auto &kind : {"thinking_delta", "text_delta"})
        writeMessage({{"type", "message_update"}, {"assistantMessageEvent", Object{{"type", kind}, {"delta", "答"}}}});
    Array final{Object{{"type", "thinking"}, {"thinking", "not text"}}, Object{{"type", "text"}, {"text", "答复"}}};
    writeMessage({{"type", "message_end"}, {"message", Object{{"role", "assistant"}, {"stopReason", "stop"},
                                                               {"content", final}}}});
    if (mode == "pi-legacy") {
        writeMessage({{"type", "auto_retry_end"}, {"success", true}});
        writeMessage({{"type", "agent_end"}});
        return;
    }
    writeMessage({{"type", "agent_end"}, {"willRetry", false}});
    writeMessage({{"type", "auto_retry_end"}, {"success", true}});
    writeMessage({{"type", "agent_settled"}, {"aborted", false}}, false);
}

static void update(const Object &change, const QString &session = "acp-thread") {
    writeMessage({{"jsonrpc", "2.0"}, {"method", "session/update"},
                  {"params", Object{{"sessionId", session}, {"update", change}}}});
}

static void chunk(const QString &text, const QString &session = "acp-thread") {
    update({{"sessionUpdate", "agent_message_chunk"}, {"content", Object{{"type", "text"}, {"text", text}}}}, session);
}

static void permission(int id, const QString &session, bool allow, const Object &tool = {{"toolCallId", "t"}}) {
    Array options{Object{{"kind", "allow_always"}, {"optionId", "always"}},
                  Object{{"kind", "reject_once"}, {"optionId", "deny"}}};
    if (allow)
        options.append(Object{{"kind", "allow_once"}, {"optionId", "once"}});
    writeMessage({{"jsonrpc", "2.0"}, {"method", "session/request_permission"}, {"id", id},
                  {"params", Object{{"sessionId", session}, {"toolCall", tool}, {"options", options}}}});
}

static void decision(int id, const QString &expected = {}) {
    const auto message = readMessage();
    const auto outcome = message["result"]["outcome"];
    EXPECT(message["id"].toInt() == id && message["jsonrpc"] == "2.0");
    EXPECT(expected.isEmpty() ? outcome["outcome"] == "cancelled" :
           outcome["outcome"] == "selected" && outcome["optionId"] == expected);
}

static void acp(const QString &mode, const QStringList &args) {
    const QStringList expected{"--acp", "two words", "$HOME", ";"};
    EXPECT(args == expected);
    const auto hello = rpc("initialize");
    EXPECT(hello["params"]["clientInfo"]["version"] == "9.8.7-test");
    EXPECT(hello["params"]["protocolVersion"].toInt() == 1);
    EXPECT(hello["params"]["clientCapabilities"].toObject().isEmpty());
    Object capabilities{{"loadSession", mode != "acp-unavailable"}};
    if (mode == "acp-resume")
        capabilities["sessionCapabilities"] = Object{{"resume", Object{}}};
    reply(hello, {{"protocolVersion", mode == "acp-version" ? 2 : 1}, {"agentCapabilities", capabilities}});
    const bool history = mode == "acp-load" || mode == "acp-resume";
    const auto open = rpc(!history ? "session/new" : mode == "acp-load" ? "session/load" : "session/resume");
    if (mode == "acp-auth") {
        writeMessage({{"jsonrpc", "2.0"}, {"id", open["id"]},
                      {"error", Object{{"code", -32000}, {"message", "Authentication required"}}}});
        return;
    }
    EXPECT(QDir(open["params"]["cwd"].toString()) == QDir::current());
    EXPECT(open["params"]["mcpServers"].isArray() && open["params"]["mcpServers"].toArray().isEmpty());
    if (history) {
        EXPECT(open["params"]["sessionId"] == "acp-thread");
        chunk("replayed old message");
    }
    Object model{{"id", "selector"}, {"type", "select"}, {"category", "model"}, {"currentValue", "default"},
                 {"options", Array{Object{{"group", "fixture"}, {"options", Array{Object{{"value", "fixture-model"}}}}}}}};
    Object session{{"configOptions", Array{model}}};
    if (!history)
        session["sessionId"] = "acp-thread";
    reply(open, session);
    if (mode == "acp-load") {
        const auto select = rpc("session/set_config_option");
        EXPECT(select["params"]["configId"] == "selector" && select["params"]["value"] == "fixture-model");
        model["currentValue"] = "fixture-model";
        reply(select, {{"configOptions", Array{model}}});
    }
    const auto prompt = rpc("session/prompt");
    EXPECT(prompt["params"]["sessionId"] == "acp-thread");
    EXPECT(prompt["params"]["prompt"][0]["text"] == "hello\n世界");
    if (mode == "acp-edit") {
        auto block = [](const QString &path, QJsonValue before, const QString &after) {
            return Object{{"type", "diff"}, {"path", path}, {"oldText", before}, {"newText", after}};
        };
        const auto file = QDir::current().filePath("a/文 件.txt");
        update({{"sessionUpdate", "tool_call"}, {"toolCallId", "one"}, {"status", "in_progress"},
                {"kind", "edit"}, {"content", Array{block(file, "same\nold\nend\n", "same\nnew\nend\n")}}});
        update({{"sessionUpdate", "tool_call_update"}, {"toolCallId", "one"}, {"status", "completed"}});
        update({{"sessionUpdate", "tool_call"}, {"toolCallId", "two"}, {"kind", "edit"}, {"status", "completed"},
                {"content", Array{block("second", QJsonValue::Null, "new file\n"),
                                  block(file, "next\nbefore\nsame\nold2\n", "next\nlast\nsame\nnew2\n"),
                                  block("large.txt", {}, QString("long\n").repeated(12000))}}});
        update({{"sessionUpdate", "tool_call"}, {"toolCallId", "three"}, {"kind", "edit"}, {"status", "failed"},
                {"content", Array{block("failed", "error", "wrong")}}});
        reply(prompt, {{"stopReason", "end_turn"}});
        return;
    }
    if (mode == "acp-title") {
        permission(49, "acp-thread", true, {{"toolCallId", "title-only"},
                                          {"title", QString(300, u'x') + " 末尾"}});
        decision(49, "once");
        reply(prompt, {{"stopReason", "end_turn"}});
        return;
    }
    chunk("foreign", "other");
    for (const auto &part : {"答", "复"})
        update({{"sessionUpdate", "agent_message_chunk"}, {"messageId", "a"},
                {"content", Object{{"type", "text"}, {"text", part}}}});
    update({{"sessionUpdate", "agent_message_chunk"}, {"messageId", "b"},
            {"content", Object{{"type", "text"}, {"text", "separate"}}}});
    update({{"sessionUpdate", "agent_thought_chunk"}, {"content", Object{{"type", "text"}, {"text", "hidden"}}}});
    update({{"sessionUpdate", "tool_call"}, {"toolCallId", "t"}, {"kind", "execute"}, {"title", "test"},
            {"rawInput", Object{{"command", "fixture"}}}, {"status", "pending"}});
    permission(51, "other", true);
    decision(51);
    permission(52, "acp-thread", true);
    if (mode == "acp-translate") {
        permission(53, "acp-thread", false, {{"toolCallId", "second"}, {"rawInput", "  Confirm\n"}});
        chunk("queued");
    } else {
        permission(53, "acp-thread", false);
    }
    if (mode == "acp-cancel") {
        decision(52);
        decision(53);
        const auto interrupt = rpc("session/cancel");
        EXPECT(!interrupt.contains("id") && interrupt["params"]["sessionId"] == "acp-thread");
        recordCancel("ACP");
        reply(prompt, {{"stopReason", "cancelled"}});
        return;
    }
    decision(52, "once");
    decision(53, "deny");
    Object result{{"type", "content"}, {"content", Object{{"type", "text"}, {"text", "done"}}}};
    update({{"sessionUpdate", "tool_call_update"}, {"toolCallId", "t"}, {"status", "completed"},
            {"content", Array{result}}});
    chunk("finished");
    reply(prompt, {{"stopReason", "end_turn"}});
    chunk("too late");
}

static void codex(const QString &mode) {
    const auto hello = rpc("initialize", false);
    EXPECT(hello["params"]["clientInfo"]["version"] == (mode == "codex-stream" ? "0.0.0" : "9.8.7-test"));
    reply(hello, {});
    rpc("initialized", false);
    const auto thread = rpc("thread/resume", false);
    EXPECT(thread["params"]["threadId"] == "c" && thread["params"]["approvalsReviewer"] == "user");
    reply(thread, {{"thread", Object{{"id", "c"}}},
                   {"sandbox", Object{{"type", mode == "codex-unsafe" ? "dangerFullAccess" : "readOnly"}}}});
    const auto prompt = rpc("turn/start", false);
    EXPECT(prompt["params"]["effort"] == "medium");
    Object fields{{"threadId", "c"}, {"turnId", "current"}, {"itemId", "cmd"}};
    Object turn{{"id", "current"}, {"status", "inProgress"}};
    const auto event = [&fields](const QString &method, const Object &extra) {
        auto message = fields;
        for (auto it = extra.begin(); it != extra.end(); ++it)
            message.insert(it.key(), it.value());
        writeMessage({{"method", method}, {"params", message}});
    };
    event("turn/completed", {{"turn", Object{{"id", "old"}, {"status", "completed"}}}});
    event("turn/started", {{"turn", turn}});
    reply(prompt, {{"turn", turn}});
    event("turn/started", {{"turn", Object{{"id", "old"}}}});
    event("item/agentMessage/delta", {{"turnId", "old"}, {"delta", "foreign"}});
    event("item/started", {{"item", Object{{"type", "commandExecution"}, {"id", "cmd"}, {"command", "test"}}}});
    event("item/commandExecution/outputDelta", {{"delta", "output"}});
    event("item/completed", {{"item", Object{{"type", "commandExecution"}, {"id", "cmd"}, {"status", "completed"}}}});
    fields.insert("reason", "Allow once");
    fields.insert("permissions", Object{{"network", Object{{"enabled", true}}}});
    writeMessage({{"id", "access"}, {"method", "item/permissions/requestApproval"}, {"params", fields}});
    if (mode == "codex-translate") {
        Object second = fields;
        second.insert("cwd", "fixture cwd");
        second.insert("reason", "Allow command?");
        writeMessage({{"id", "edit"}, {"method", "item/fileChange/requestApproval"}, {"params", second}});
        event("item/agentMessage/delta", {{"delta", "queued"}});
    }
    const auto answer = readMessage();
    EXPECT(answer["id"] == "access" && answer["result"]["scope"] == "turn");
    EXPECT(answer["result"]["permissions"] == fields.value("permissions"));
    if (mode == "codex-translate") {
        const auto reject = readMessage();
        EXPECT(reject["id"] == "edit" && reject["result"]["decision"] == "decline");
    }
    turn["status"] = "completed";
    event("turn/completed", {{"turn", turn}});
}

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    const auto mode = qEnvironmentVariable("RELAY_ADAPTER_CASE");
    EXPECT(QDir::current().dirName() == "test project");
    EXPECT(QDir(qEnvironmentVariable("HOME")) == QDir::current());
    auto args = app.arguments().mid(1);
    if (mode == "pi-script") {
        EXPECT(!args.isEmpty() && args.takeFirst() == QDir::current().filePath("entry point.js"));
    }
    if (mode == "transport") {
        const auto message = readMessage();
        EXPECT(message["question"] == "hello\n世界");
        const auto frame = QJsonDocument(Object{{"answer", "答复"}}).toJson(QJsonDocument::Compact);
        const auto split = frame.indexOf("答") + 1;
        std::cout << "\n \r\n" << frame.left(split).toStdString() << std::flush;
        QThread::msleep(8);
        std::cout << frame.mid(split).toStdString() << "\r\n";
        writeMessage({{"end", true}}, false);
        return 0;
    }
    if (mode == "bad-frame") {
        std::cout << "{\"ok\":true}\n[]\n{\"late\":true}\n" << std::flush;
        return 0;
    }
    if (mode == "crash") {
        // Pi sends a request on startup. Read it before exiting so a broken pipe
        // cannot mask the exit code. The bare transport test sends no request.
        if (!args.isEmpty())
            EXPECT(readMessage()["type"] == "get_state");
        std::cerr << "private stderr content" << std::endl;
        return 37;
    }
    if (mode == "idle") {
        QThread::msleep(8000);
        return 0;
    }
    if (mode == "oversized") {
        const std::string block(16384, 'x');
        for (int i = 0; i < 2049; ++i)
            std::cout << block;
        std::cout << std::flush;
        return 0;
    }
    if (mode.startsWith("pi-"))
        pi(mode, args);
    else if (mode.startsWith("acp-"))
        acp(mode, args);
    else if (mode.startsWith("codex-"))
        codex(mode);
    else
        return 111;
}
