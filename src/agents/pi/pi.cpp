#include "pi.h"

#include <QJsonArray>
#include <QRegularExpression>

namespace {
QString textContent(const QJsonObject &message) {
    QString text;
    for (const QJsonValue block : message["content"].toArray()) {
        if (block["type"] == "text")
            text += block["text"].toString();
    }
    return text;
}

bool sessionId(const QString &id) {
    // --session also accepts arbitrary file paths. Relay only resumes by a full ID.
    static const QRegularExpression pattern(R"(\A[A-Za-z0-9](?:[A-Za-z0-9_.-]*[A-Za-z0-9])?\z)");
    return pattern.match(id).hasMatch();
}
}

Pi::Pi(const QString &program, QObject *parent) : StdioAgent("Pi", program, parent) {}

void Pi::start(const Turn &input) {
    if (!input.thread.isEmpty() && !sessionId(input.thread)) {
        finish(tr("Invalid Pi session ID. Start a new session."));
        return;
    }
    if (input.model.startsWith('-') || input.model.startsWith('@') || input.model.contains(QChar::Null)
        || input.effort.startsWith('-') || input.effort.startsWith('@') || input.effort.contains(QChar::Null)) {
        finish(tr("Check the Pi model and reasoning effort."));
        return;
    }
    QStringList args{"--mode", "rpc"};
    if (!input.writable) {
        // Limit Pi's built-in tool surface. This is not an OS filesystem sandbox.
        args << "--no-approve" << "--no-extensions" << "--no-skills" << "--no-prompt-templates"
             << "--tools" << "read,grep,find,ls";
    }
    if (!input.thread.isEmpty())
        args << "--session" << input.thread;
    if (!input.model.isEmpty())
        args << "--model" << input.model;
    if (!input.effort.isEmpty())
        args << "--thinking" << input.effort;
    launch(input, args);
}

void Pi::connected() {
    send({{"id", "state"}, {"type", "get_state"}});
}

void Pi::response(const Object &message) {
    const auto id = message["id"].toString();
    const auto command = message["command"].toString();
    const auto data = message["data"].toObject();
    if (stopping()) {
        if (id == "abort" && command == "abort")
            finish();
        return;
    }
    if (running() || ((id != "state" || command != "get_state") && (id != "prompt" || command != "prompt")))
        return;
    if (!message["success"].toBool()) {
        finish(message["error"].toString(tr("Pi request failed.")));
        return;
    }
    if (id == "state" && !promptSent) {
        const auto thread = data["sessionId"].toString();
        if (!sessionId(thread) || (!turn.thread.isEmpty() && thread != turn.thread)) {
            finish(tr("Pi returned a different session ID."));
            return;
        }
        if (data["model"].toObject()["id"] == "unknown") {
            finish(tr("Pi could not find an available model. Sign in and configure a model in the Pi CLI."));
            return;
        }
        turn.thread = thread;
        promptSent = true;
        send({{"id", "prompt"}, {"type", "prompt"}, {"message", turn.prompt}});
    } else if (id == "prompt" && promptSent) {
        if (data["disposition"] == "handled") {
            // A slash command handled by an extension does not start an agent run.
            finish();
            return;
        }
        ready();
        emit threadReady(turn.thread);
    }
}

void Pi::receive(const Object &message) {
    const auto type = message["type"].toString();
    if (type == "response") {
        response(message);
    } else if (type == "extension_ui_request") {
        extensionUi(message);
    } else if (!promptSent) {
        return;
    } else if (type == "agent_settled" || (type == "agent_end" && !message.contains("willRetry"))) {
        // A single prompt can span several agent_end events during compaction or retry.
        // Older builds without willRetry have no separate settlement event.
        finish(runError, aborted || message["aborted"].toBool());
    } else if (stopping()) {
        return;
    } else if (type == "agent_start" && !running()) {
        // Some versions acknowledge the prompt after the first streaming event.
        ready();
        emit threadReady(turn.thread);
    } else if (type == "message_update") {
        const auto event = message["assistantMessageEvent"].toObject();
        if (event["type"] == "text_delta") {
            if (messageId.isEmpty())
                messageId = QString::number(++messageCount);
            emit assistant(messageId, event["delta"].toString(), false);
        }
    } else if (type == "message_end" && message["message"]["role"] == "assistant") {
        const auto answer = message["message"].toObject();
        const auto text = textContent(answer);
        if (!text.isEmpty() || !messageId.isEmpty()) {
            if (messageId.isEmpty())
                messageId = QString::number(++messageCount);
            emit assistant(messageId, text, true);
            messageId.clear();
        }
        const auto reason = answer["stopReason"].toString();
        aborted = reason == "aborted";
        runError.clear();
        if (reason == "error")
            runError = answer["errorMessage"].toString(tr("Pi request failed."));
        else if (reason == "length")
            runError = tr("The Pi reply reached the length limit.");
    } else if (type == "auto_retry_start") {
        emit activity("pi-retry", "info", tr("Pi is retrying"), message["errorMessage"].toString(), "running");
    } else if (type == "auto_retry_end") {
        const auto success = message["success"].toBool();
        if (!success)
            runError = message["finalError"].toString(tr("Pi could not complete the retry."));
        emit activity("pi-retry", "info", tr("Pi retried"), runError, success ? "completed" : "failed");
    } else if (type.startsWith("tool_execution_")) {
        tool(message);
    }
}

void Pi::tool(const Object &message) {
    const auto id = message["toolCallId"].toString();
    const auto name = message["toolName"].toString();
    const bool done = message["type"] == "tool_execution_end";
    if (message.contains("args"))
        arguments.insert(id, message["args"].toObject());
    const auto args = done ? arguments.take(id) : arguments.value(id);
    const auto path = args["path"].toString();
    QString kind = "info";
    QString label = name;
    if (name == "bash") {
        kind = "terminal";
        label = args["command"].toString(name);
    } else if (name == "read" || name == "edit" || name == "write") {
        kind = name == "read" ? "read" : "edit";
        label += " " + path;
    } else if (name == "grep" || name == "find" || name == "ls") {
        kind = "search";
        label += " " + args["pattern"].toString() + " " + path;
    }
    const auto result = message[done ? "result" : "partialResult"].toObject();
    if (done && name == "edit" && !message["isError"].toBool()) {
        edits.patch(turn.directory, path, result["details"]["patch"].toString());
        editsChanged();
    }
    const auto state = done ? (message["isError"].toBool() ? "failed" : "completed") : "running";
    emit activity(id, kind, label.trimmed(), textContent(result).right(32000), state);
}

void Pi::extensionUi(const Object &message) {
    const auto method = message["method"].toString();
    const auto id = message["id"].toString();
    if (method == "notify") {
        emit activity({}, "info", tr("Pi extension notification"), message["message"].toString(), "completed");
        return;
    }
    if (method != "confirm" && method != "select" && method != "input" && method != "editor")
        return;
    const auto text = message["message"].toString();
    if (method != "confirm" || !turn.writable || stopping() || id.isEmpty() || text.trimmed().isEmpty()) {
        reply(id, {{"cancelled", true}});
        emit activity({}, "info", tr("Pi extension request cancelled"), message["title"].toString(), "declined");
        return;
    }
    if (const int timeout = message["timeout"].toInt(); timeout > 0)
        QTimer::singleShot(timeout, this, [this, id] { resolved(id); });
    const auto card = [title = message["title"], text] {
        return QVariantMap{{"title", title.toString(tr("Confirm Pi extension request"))}, {"detail", text},
                           {"reason", tr("A Pi extension sent this request and controls what happens if you confirm.")}, {"scope", tr("Confirm")}};
    };
    ask(id, card, {{"confirmed", true}}, {{"confirmed", false}}, {{"cancelled", true}});
}

void Pi::reply(const QJsonValue &id, const Object &payload) {
    Object message = payload;
    message.insert("type", "extension_ui_response");
    message.insert("id", id);
    send(message);
}

void Pi::cancel() {
    send({{"id", "abort"}, {"type", "abort"}});
}
