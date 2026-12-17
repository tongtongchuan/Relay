#pragma once

#include "Approval.h"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QSet>

#include <functional>
#include <optional>

namespace relay {

class AppServerRpc final : public QObject
{
    Q_OBJECT

public:
    using QObject::QObject;
    using Reply = std::function<void(const QJsonObject &)>;
    enum class Failure { Rejected, Timeout };
    using Rejection = std::function<void(Failure)>;

    static constexpr int MaxClosedApprovals = MaxApprovalRecords;
    void receiveLine(const QByteArray &line);
    static bool isIdentifier(const QString &value);
    void request(const QString &method, const QJsonObject &params, int timeoutMs, Reply reply,
                 Rejection reject = {});
    void notify(const QString &method);
    void receive(const QJsonObject &message);
    void reset();

signals:
    void outbound(const QJsonObject &message, const std::optional<ApprovalOrigin> &denial = {});
    void notification(const QString &method, const QJsonObject &params);
    void invalidMessage();
    void invalidJson();
    void approvalLimitReached();
    void failed(const QString &method, Failure reason);

private:
    struct Pending {
        QString method;
        Reply reply;
        Rejection reject;
    };
    void rejectPending(const Pending &pending, Failure reason);
    void rejectRequest(const QJsonValue &id, const QString &method, const QJsonObject &params);
    enum class ApprovalRecord { Added, Duplicate, LimitReached };
    ApprovalRecord rememberApproval(const QJsonValue &id);

    QHash<qint64, Pending> m_pending;
    QSet<QByteArray> m_closedApprovals;
    qint64 m_nextId = 1;
};

} // namespace relay
