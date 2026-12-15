#include "acp.h"

#include <QJsonArray>
#include <QJsonDocument>

namespace {
bool offers(const QJsonArray &options, const QString &value) {
    for (const QJsonValue option : options) {
        if (option["value"].toString() == value)
            return true;
        for (const QJsonValue groupEntry : option["options"].toArray()) {
            if (groupEntry["value"].toString() == value)
                return true;
        }
    }
    return false;
}

QJsonObject merge(QJsonObject tool, const QJsonObject &update) {
    for (auto it = update.begin(); it != update.end(); ++it)
        tool.insert(it.key(), it.value());
    return tool;
}

QString describeInput(const QJsonValue &input) {
    if (!input.toObject().isEmpty() || !input.toArray().isEmpty())
        return QString::fromUtf8(QJsonDocument::fromVariant(input.toVariant()).toJson(QJsonDocument::Indented)).trimmed();
    return input.toString();
}

QString withLocations(const QString &operation, const QJsonArray &locations) {
    QStringList details;
    if (!operation.trimmed().isEmpty())
        details << operation;
    for (const QJsonValue location : locations) {
        const auto path = location["path"].toString();
        if (!path.trimmed().isEmpty())
            details << path;
    }
    return details.join('\n');
}

QJsonObject selected(const QString &optionId) {
    return {{"outcome", QJsonObject{{"outcome", "selected"}, {"optionId", optionId}}}};
}
const QJsonObject cancelled{{"outcome", QJsonObject{{"outcome", "cancelled"}}}};
}

Acp::Acp(const QString &program, QStringList args, QObject *parent)
    : JsonRpcAgent("ACP", program, parent), arguments(std::move(args)) {}

void Acp::start(const Turn &input) {
    if (!input.writable) {
        finish(tr("The external ACP program manages file access. Only enable write access if you trust this program."));
        return;
    }
    if (!input.effort.isEmpty()) {
        finish(tr("ACP does not support reasoning effort. Choose Auto."));
        return;
    }
    launch(input, arguments);
}

void Acp::connected() {
    // Never advertise client-side file or terminal access. The CLI controls its own tools.
    request("initialize", {{"protocolVersion", 1}, {"clientCapabilities", Object{}},
                           {"clientInfo", clientInfo("relay")}});
}

void Acp::result(const QString &method, const Object &payload) {
    if (method == "initialize") {
        if (payload["protocolVersion"].toInt() != 1) {
            finish(tr("This ACP program does not support protocol version 1."));
            return;
        }
        const auto capabilities = payload["agentCapabilities"].toObject();
        Object params{{"cwd", turn.directory}, {"mcpServers", QJsonArray{}}};
        if (turn.thread.isEmpty()) {
            request("session/new", params);
        } else {
            params.insert("sessionId", turn.thread);
            if (capabilities["sessionCapabilities"]["resume"].isObject())
                request("session/resume", params);
            else if (capabilities["loadSession"].toBool())
                request("session/load", params);
            else
                finish(tr("This ACP program cannot resume sessions. Start a new session."));
        }
    } else if (method == "session/new" || method == "session/resume" || method == "session/load") {
        const auto id = payload["sessionId"].toString(turn.thread);
        if (id.isEmpty() || (!turn.thread.isEmpty() && id != turn.thread)) {
            finish(tr("ACP returned a different session ID."));
            return;
        }
        turn.thread = id;
        emit threadReady(id);
        chooseModel(payload);
    } else if (method == "session/set_config_option") {
        for (const QJsonValue option : payload["configOptions"].toArray()) {
            if (option["id"] == modelOption && option["currentValue"] == turn.model) {
                prompt();
                return;
            }
        }
        finish(tr("The ACP program did not confirm the selected model."));
    } else if (method == "session/set_model") {
        prompt();
    } else if (method == "session/prompt") {
        const auto reason = payload["stopReason"].toString();
        if (!stopping() && reason == "end_turn")
            finishMessage();
        if (reason == "end_turn" || reason == "cancelled")
            finish({}, reason == "cancelled");
        else if (reason == "max_tokens")
            finish(tr("The ACP reply reached the length limit."));
        else if (reason == "max_turn_requests")
            finish(tr("ACP reached the tool call limit for this turn."));
        else if (reason == "refusal")
            finish(tr("The ACP program declined this request."));
        else
            finish(tr("ACP reported an unknown stop reason (%1).").arg(reason));
    }
}

void Acp::chooseModel(const Object &payload) {
    if (turn.model.isEmpty()) {
        prompt();
        return;
    }
    for (const QJsonValue option : payload["configOptions"].toArray()) {
        if (option["category"] != "model" || option["type"] != "select")
            continue;
        if (option["currentValue"] == turn.model) {
            prompt();
            return;
        }
        modelOption = option["id"].toString();
        if (!modelOption.isEmpty() && offers(option["options"].toArray(), turn.model)) {
            request("session/set_config_option", {{"sessionId", turn.thread}, {"configId", modelOption},
                                                  {"value", turn.model}});
            return;
        }
    }
    // Earlier servers advertise models separately, without configOptions.
    const auto models = payload["models"].toObject();
    if (models["currentModelId"] == turn.model) {
        prompt();
        return;
    }
    for (const QJsonValue model : models["availableModels"].toArray()) {
        if (model["modelId"] == turn.model) {
            request("session/set_model", {{"sessionId", turn.thread}, {"modelId", turn.model}});
            return;
        }
    }
    finish(tr("This ACP program does not offer %1. Choose the default model or an available model.").arg(turn.model));
}

void Acp::prompt() {
    ready();
    request("session/prompt", {{"sessionId", turn.thread},
                               {"prompt", QJsonArray{Object{{"type", "text"}, {"text", turn.prompt}}}}});
}

void Acp::finishMessage() {
    if (!streamedText.isEmpty()) {
        emit assistant(QString::number(messageCount), streamedText, true);
        streamedText.clear();
        streamId.clear();
    }
}

void Acp::notification(const QString &method, const Object &params) {
    // session/load replays old messages before replying. The workbench already has them.
    if (!running() || method != "session/update" || params["sessionId"] != turn.thread)
        return;
    const auto update = params["update"].toObject();
    const auto type = update["sessionUpdate"].toString();
    if (type == "agent_message_chunk" && update["content"]["type"] == "text") {
        const auto delta = update["content"]["text"].toString();
        if (delta.isEmpty())
            return;
        const auto id = update["messageId"].toString();
        if (streamId != id)
            finishMessage();
        if (streamedText.isEmpty()) {
            streamId = id;
            ++messageCount;
        }
        streamedText += delta;
        emit assistant(QString::number(messageCount), delta, false);
    } else if (type == "tool_call" || type == "tool_call_update") {
        if (type == "tool_call" && streamId.isEmpty())
            finishMessage();
        updateTool(update);
    } else if (type == "plan") {
        QStringList steps;
        for (const QJsonValue entry : update["entries"].toArray())
            steps << entry["content"].toString();
        emit activity("acp-plan", "info", tr("Plan"), steps.join('\n'), "completed");
    }
}

void Acp::updateTool(const Object &update) {
    const auto id = update["toolCallId"].toString();
    if (id.isEmpty())
        return;
    const auto tool = merge(tools.take(id), update);
    const auto type = tool["kind"].toString();
    QString kind = "info";
    if (type == "execute")
        kind = "terminal";
    else if (type == "read")
        kind = "read";
    else if (type == "edit" || type == "delete" || type == "move")
        kind = "edit";
    else if (type == "search" || type == "fetch")
        kind = "search";
    const auto status = tool["status"].toString();
    QStringList lines;
    for (const QJsonValue block : tool["content"].toArray()) {
        if (block["type"] == "content" && block["content"]["type"] == "text")
            lines << block["content"]["text"].toString();
        else if (block["type"] == "diff") {
            const auto path = block["path"].toString();
            lines << path;
            if (status == "completed" && (block["newText"].isString() ||
                                          (type == "delete" && block["newText"].isNull()))) {
                edits.replace(turn.directory, path, block["oldText"].toString(), block["newText"].toString());
                editsChanged();
            }
        }
    }
    const bool done = status == "completed" || status == "failed";
    if (!done)
        tools.insert(id, tool);
    const auto details = lines.isEmpty() ? withLocations(describeInput(tool["rawInput"]), tool["locations"].toArray())
                                         : lines.join('\n');
    emit activity("tool/" + id, kind, tool["title"].toString(tr("Tool call")), details.right(32000),
                  done ? status : "running");
}

void Acp::serverRequest(const QString &method, const QJsonValue &id, const Object &params) {
    if (method != "session/request_permission") {
        JsonRpcAgent::serverRequest(method, id, params);
        return;
    }
    if (!running() || params["sessionId"] != turn.thread) {
        reply(id, cancelled);
        return;
    }
    const auto update = params["toolCall"].toObject();
    const auto tool = merge(tools.value(update["toolCallId"].toString()), update);
    // A location names a target, but the title may be the only description
    // of the operation. Keep it in the scrollable, copied and saved body.
    const auto input = describeInput(tool["rawInput"]);
    const auto title = tool["title"].toString();
    const bool useTitle = input.trimmed().isEmpty();
    const auto detail = withLocations(useTitle ? title : input, tool["locations"].toArray());
    const auto heading = useTitle ? QString() : title;
    QString allow, reject;
    for (const QJsonValue option : params["options"].toArray()) {
        if (option["kind"] == "allow_once")
            allow = option["optionId"].toString();
        else if (option["kind"] == "reject_once")
            reject = option["optionId"].toString();
    }
    const bool identified = !detail.isEmpty();
    const auto card = [heading, detail, identified, single = !allow.isEmpty()] {
        const auto reason = !identified ? tr("This request cannot be approved because the operation details are missing.")
                          : !single ? tr("This program does not offer one-time approval.") : QString();
        return QVariantMap{{"title", heading.trimmed().isEmpty() ? tr("Allow tool call?") : heading},
                           {"detail", detail},
                           {"reason", reason}, {"scope", tr("Allow once")}};
    };
    ask(id, card, !identified || allow.isEmpty() ? Object{} : selected(allow),
        reject.isEmpty() ? cancelled : selected(reject), cancelled);
}

void Acp::cancel() {
    notify("session/cancel", {{"sessionId", turn.thread}});
}
