#include "codex.h"

#include <QDir>
#include <QJsonArray>
#include <QJsonDocument>

Codex::Codex(QString executable, QObject *parent) : JsonRpcAgent("Codex", executable, parent) {}

void Codex::start(const Turn &input) {
    launch(input, {"app-server", "--listen", "stdio://"});
}

void Codex::connected() {
    request("initialize", {{"clientInfo", clientInfo("relay_desktop")}});
}

void Codex::result(const QString &method, const Object &payload) {
    if (stopping())
        return;
    if (method == "initialize") {
        notify("initialized", {});
        Object params{{"cwd", turn.directory}, {"approvalPolicy", "on-request"},
                      {"approvalsReviewer", "user"},
                      {"sandbox", turn.writable ? "workspace-write" : "read-only"}};
        if (!turn.model.isEmpty())
            params.insert("model", turn.model);
        if (!turn.thread.isEmpty()) {
            params.insert("threadId", turn.thread);
            params.insert("excludeTurns", true);
        }
        request(turn.thread.isEmpty() ? "thread/start" : "thread/resume", params);
    } else if (method == "thread/start" || method == "thread/resume") {
        const QString id = payload["thread"].toObject()["id"].toString();
        if (id.isEmpty() || (!turn.thread.isEmpty() && id != turn.thread)) {
            finish(tr("Codex returned a different thread ID."));
            return;
        }
        const auto sandbox = payload["sandbox"].toObject()["type"].toString();
        if ((payload.contains("sandbox") && sandbox != (turn.writable ? "workspaceWrite" : "readOnly"))
            || (payload.contains("approvalPolicy") && payload["approvalPolicy"] != "on-request")
            || (payload.contains("approvalsReviewer") && payload["approvalsReviewer"] != "user")) {
            finish(tr("Codex did not apply the selected sandbox or manual approval policy. Check your CLI configuration."));
            return;
        }
        if (payload.contains("cwd") && QDir(payload["cwd"].toString()) != QDir(turn.directory)) {
            finish(tr("The working directory returned by Codex does not match this workspace."));
            return;
        }
        turn.thread = id;
        emit threadReady(id);
        const QJsonArray input{Object{{"type", "text"}, {"text", turn.prompt}}};
        Object params{{"threadId", id}, {"input", input}};
        if (!turn.effort.isEmpty())
            params.insert("effort", turn.effort);
        sentPrompt = true;
        request("turn/start", params);
    } else if (method == "turn/start") {
        const auto id = payload["turn"].toObject()["id"].toString();
        if (id.isEmpty() || (!turnId.isEmpty() && id != turnId)) {
            finish(tr("Codex returned a different turn ID."));
            return;
        }
        turnId = id;
        ready();
    }
}

void Codex::notification(const QString &method, const Object &p) {
    if (!sentPrompt || p["threadId"].toString() != turn.thread)
        return;
    if (method == "turn/started" && turnId.isEmpty()) {
        // Fast turns may stream before the matching turn/start response.
        turnId = p["turn"].toObject()["id"].toString();
        if (!turnId.isEmpty())
            ready();
    }
    if (turnId.isEmpty() || (p.contains("turnId") && p["turnId"].toString() != turnId))
        return;
    if (method == "turn/completed") {
        const auto completed = p["turn"].toObject();
        if (completed["id"].toString() != turnId)
            return;
        const auto status = completed["status"].toString();
        if (status == "completed" || status == "interrupted")
            finish({}, status == "interrupted");
        else
            finish(completed["error"].toObject()["message"].toString(tr("This turn failed.")));
    } else if (stopping()) {
        return;
    } else if (method == "serverRequest/resolved") {
        resolved(p["requestId"]);
    } else if (method == "item/agentMessage/delta") {
        emit assistant(p["itemId"].toString(), p["delta"].toString(), false);
    } else if (method == "item/commandExecution/outputDelta") {
        const auto id = p["itemId"].toString();
        if (commands.contains(id)) {
            output[id] = (output.value(id) + p["delta"].toString()).right(32000);
            emit activity(id, "terminal", commands.value(id), output.value(id), "running");
        }
    } else if (method == "turn/diff/updated") {
        emit diff(p["diff"].toString());
    } else if (method == "item/started" || method == "item/completed") {
        itemChanged(p["item"].toObject(), method == "item/completed");
    } else if (method == "error" && !p["willRetry"].toBool()) {
        finish(p["error"].toObject()["message"].toString(tr("Codex request failed.")));
    }
}

void Codex::itemChanged(const Object &item, bool done) {
    const auto type = item["type"].toString();
    const auto id = item["id"].toString();
    const auto state = done ? item["status"].toString("completed") : QStringLiteral("running");
    if (id.isEmpty())
        return;
    if (type == "agentMessage" && done) {
        emit assistant(id, item["text"].toString(), true);
    } else if (type == "commandExecution") {
        const auto command = item["command"].toString(commands.value(id));
        if (done)
            commands.remove(id);
        else
            commands.insert(id, command);
        const auto actions = item["commandActions"].toArray();
        const auto action = actions.size() == 1 ? actions.first().toObject()["type"].toString() : QString();
        const auto kind = action == "read" ? "read" : action == "search" || action == "listFiles" ? "search" : "terminal";
        emit activity(id, kind, command, item["aggregatedOutput"].toString(output.take(id)).right(32000), state);
    } else if (type == "fileChange") {
        QStringList paths;
        for (const auto &change : item["changes"].toArray())
            paths << change.toObject()["path"].toString();
        if (done)
            changePaths.remove(id);
        else
            changePaths.insert(id, paths.join('\n'));
        const auto label = paths.size() == 1 ? paths.first() : tr("%1 files").arg(paths.size());
        emit activity(id, "edit", label, paths.join('\n'), state);
    } else if (type == "webSearch") {
        emit activity(id, "search", tr("Search"), item["query"].toString(), state);
    } else if (type == "mcpToolCall" || type == "dynamicToolCall" || type == "collabAgentToolCall") {
        emit activity(id, "info", item["tool"].toString(tr("Tool call")),
                      item["error"].toObject()["message"].toString(item["server"].toString()), state);
    } else if (type == "plan" && done) {
        emit activity(id, "info", tr("Plan"), item["text"].toString(), state);
    }
}

void Codex::serverRequest(const QString &method, const QJsonValue &id, const Object &p) {
    const bool command = method == "item/commandExecution/requestApproval";
    const bool files = method == "item/fileChange/requestApproval";
    const bool permissions = method == "item/permissions/requestApproval";
    if (!command && !files && !permissions) {
        JsonRpcAgent::serverRequest(method, id, p);
        return;
    }
    const Object deny = permissions ? Object{{"permissions", Object{}}, {"scope", "turn"}}
                                    : Object{{"decision", "decline"}};
    if (!running() || p["threadId"].toString() != turn.thread || p["turnId"].toString() != turnId) {
        reply(id, deny);
        return;
    }
    const char *title = command ? QT_TR_NOOP("Allow command?") : QT_TR_NOOP("Allow file changes?");
    QString detail = command ? p["command"].toString() : changePaths.value(p["itemId"].toString());
    const char *scope = QT_TR_NOOP("Allow once");
    Object allow{{"decision", "accept"}};
    const QString root = p["grantRoot"].toString();
    const auto network = p["networkApprovalContext"].toObject();
    if (permissions) {
        // Show all requested permissions. An explicit approval never lasts beyond this turn.
        const auto grants = p["permissions"].toObject();
        title = QT_TR_NOOP("Grant additional permissions for this turn?");
        scope = QT_TR_NOOP("Allow for this turn");
        if (!grants.isEmpty()) {
            detail = QString::fromUtf8(QJsonDocument(grants).toJson(QJsonDocument::Indented)).trimmed();
            allow = Object{{"permissions", grants}, {"scope", "turn"}};
        } else {
            detail.clear();
        }
    } else if (files && !root.isEmpty()) {
        title = QT_TR_NOOP("Allow directory writes for this session?");
        scope = QT_TR_NOOP("Allow for this session");
        detail = root;
    } else if (command && !network.isEmpty()) {
        title = QT_TR_NOOP("Allow network access?");
        detail = network["host"].toString().isEmpty() ? QString() :
                 network["protocol"].toString() + "://" + network["host"].toString() + "\n" + detail;
    } else if (command && p["kind"] == "writeStdin") {
        title = QT_TR_NOOP("Allow terminal input?");
    }
    const bool identified = !detail.trimmed().isEmpty();
    if (!identified)
        allow = {};
    const auto card = [title, scope, detail, identified, dir = p["cwd"].toString(), reason = p["reason"].toString()] {
        QString text = identified ? detail : tr("This request cannot be approved because the operation details are missing.");
        if (!dir.isEmpty())
            text += "\n" + dir;
        return QVariantMap{{"title", tr(title)}, {"detail", text}, {"reason", reason}, {"scope", tr(scope)}};
    };
    ask(id, card, allow, deny, permissions ? deny : Object{{"decision", "cancel"}});
}

void Codex::cancel() {
    request("turn/interrupt", {{"threadId", turn.thread}, {"turnId", turnId}});
}
