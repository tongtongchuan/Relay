#include "AppServerRpc.h"

#include <QCryptographicHash>
#include <QJsonArray>
#include <QTimer>

#include <utility>

namespace relay {
namespace {

using namespace Qt::Literals::StringLiterals;
constexpr auto idKey = "id"_L1;
constexpr auto errorKey = "error"_L1;
constexpr auto codeKey = "code"_L1;

bool isInteger(const QJsonValue &value)
{
    return value.isDouble() && QJsonValue(value.toInteger()) == value;
}

bool validError(const QJsonObject &error)
{
    return isInteger(error.value(codeKey)) && error.value("message").isString();
}

bool validId(const QJsonValue &id)
{
    return id.isString() || isInteger(id);
}

Approval readApproval(const QString &method, const QJsonObject &params)
{
    if (method == "item/commandExecution/requestApproval" || method == "item/fileChange/requestApproval") {
        const auto choices = params.value("availableDecisions");
        const bool decline = choices.isUndefined() || choices.isNull() || choices.toArray().contains("decline");
        const auto kind = method == "item/commandExecution/requestApproval"
            ? ApprovalKind::Command : ApprovalKind::FileChange;
        return {kind, decline, choices.toArray().contains("cancel")};
    }
    if (method == "item/permissions/requestApproval")
        return {ApprovalKind::Permissions};
    if (method == "mcpServer/elicitation/request")
        return {ApprovalKind::Elicitation};
    if (method == "execCommandApproval" || method == "applyPatchApproval")
        return {ApprovalKind::Legacy};
    return {ApprovalKind::Unknown};
}

QJsonObject encodeDecision(const Approval &request)
{
    switch (request.decision()) {
    case Decision::Decline:
        return {{request.kind == ApprovalKind::Elicitation ? "action" : "decision", "decline"}};
    case Decision::Cancel: return {{"decision", "cancel"}};
    case Decision::NoPermissions: return {{"permissions", QJsonObject{}}, {"scope", "turn"}};
    case Decision::Abort: return {{"decision", "abort"}};
    case Decision::Unsupported: return {};
    }
    Q_UNREACHABLE();
}

} // namespace

bool AppServerRpc::isIdentifier(const QString &value)
{
    return value.size() <= 1024 && !value.trimmed().isEmpty() && !value.contains(QChar::Null);
}

void AppServerRpc::request(const QString &method, const QJsonObject &params, int timeoutMs, Reply reply,
                           Rejection reject)
{
    const auto id = m_nextId++;
    m_pending.insert(id, {method, std::move(reply), std::move(reject)});
    QTimer::singleShot(timeoutMs, this, [this, id] {
        if (m_pending.contains(id))
            rejectPending(m_pending.take(id), Failure::Timeout);
    });
    emit outbound({{"id", id}, {"method", method}, {"params", params}});
}

void AppServerRpc::rejectPending(const Pending &pending, Failure reason)
{
    // Server error bodies can contain sensitive data. Give the caller a
    // reason it can handle locally, or fail the connection by default.
    if (pending.reject)
        pending.reject(reason);
    else
        emit failed(pending.method, reason);
}

void AppServerRpc::notify(const QString &method)
{
    emit outbound({{"method", method}});
}

AppServerRpc::ApprovalRecord AppServerRpc::rememberApproval(const QJsonValue &id)
{
    // A string QJsonValue can share the entire request. Hash only the scalar
    // JSON so the key has a fixed size and distinguishes 7 from "7".
    const auto key = QCryptographicHash::hash(id.toJson(QJsonValue::JsonFormat::Compact),
                                              QCryptographicHash::Sha256);
    if (m_closedApprovals.contains(key))
        return ApprovalRecord::Duplicate;
    // Eviction would let a replay receive a second answer on this connection.
    if (m_closedApprovals.size() >= MaxClosedApprovals) {
        emit approvalLimitReached();
        return ApprovalRecord::LimitReached;
    }
    m_closedApprovals.insert(key);
    return ApprovalRecord::Added;
}

void AppServerRpc::rejectRequest(const QJsonValue &id, const QString &method,
                                 const QJsonObject &params)
{
    const auto result = encodeDecision(readApproval(method, params));
    std::optional<ApprovalOrigin> approval;
    if (!result.isEmpty() || method.endsWith("requestApproval")) {
        if (rememberApproval(id) != ApprovalRecord::Added)
            return;
        const auto identifier = [&](const QString &name) {
            const auto value = params.value(name).toString();
            return isIdentifier(value) ? value : QString{};
        };
        approval = ApprovalOrigin{identifier("threadId"), identifier("turnId"), identifier("itemId")};
    }
    if (result.isEmpty()) {
        const QJsonObject error{{"code", -32601}, {"message", "Unsupported server request"}};
        emit outbound({{"id", id}, {"error", error}}, approval);
    } else {
        emit outbound({{"id", id}, {"result", result}}, approval);
    }
}

void AppServerRpc::receive(const QJsonObject &message)
{
    const auto id = message.value(idKey);
    const auto method = message.value("method");
    const bool hasResult = message.contains("result");
    const bool hasError = message.contains(errorKey);
    // Server requests can use the same ID as our own pending requests.
    if (!method.isUndefined()) {
        const auto params = message.value("params");
        if (!method.isString() || method.toString().isEmpty() || hasResult || hasError
            || (!params.isUndefined() && !params.isObject())) {
            emit invalidMessage();
        } else if (id.isUndefined()) {
            const auto fields = params.toObject();
            if ((method == "thread/closed" || method == "thread/settings/updated"
                 || method == "serverRequest/resolved")
                && !isIdentifier(fields.value("threadId").toString())) {
                emit invalidMessage();
                return;
            }
            if (method == "serverRequest/resolved") {
                const auto requestId = fields.value("requestId");
                if (!validId(requestId)) {
                    emit invalidMessage();
                    return;
                }
                if (rememberApproval(requestId) == ApprovalRecord::LimitReached)
                    return;
            }
            emit notification(method.toString(), fields);
        } else if (validId(id)) {
            rejectRequest(id, method.toString(), params.toObject());
        } else {
            emit invalidMessage();
        }
        return;
    }

    // Reject malformed envelopes without consuming a pending request. A
    // well-formed late or duplicate reply is harmless and can be ignored.
    if (!validId(id) || hasResult == hasError
        || (hasError && !validError(message.value(errorKey).toObject()))) {
        emit invalidMessage();
        return;
    }
    const auto key = id.toInteger(-1);
    if (!m_pending.contains(key))
        return;

    if (hasResult && !message.value("result").isObject()) {
        emit invalidMessage();
        return;
    }
    const auto pending = m_pending.take(key);
    if (hasError)
        rejectPending(pending, Failure::Rejected);
    else
        pending.reply(message.value("result").toObject());
}

void AppServerRpc::reset()
{
    // Never reuse IDs across connections, including IDs captured by timeout callbacks.
    m_pending.clear();
    m_closedApprovals.clear();
}

} // namespace relay
