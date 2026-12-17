#include "TurnStream.h"
#include "TurnDecoder.h"

#include <QJsonArray>

namespace relay {

TurnStream::TurnStream(AppServerRpc &rpc, QObject *parent) : QObject(parent), m_rpc(rpc)
{
    m_flush.setSingleShot(true);
    m_flush.setInterval(20);
    connect(&m_flush, &QTimer::timeout, &m_turn, &Turn::flush);
    connect(&m_turn, &Turn::pending, this, [this] {
        if (!m_flush.isActive())
            m_flush.start();
    });
    connect(&m_turn, &Turn::updated, this, &TurnStream::updated);
    connect(&m_turn, &Turn::invalidMessage, this, &TurnStream::invalidMessage);
    connect(&m_rpc, &AppServerRpc::notification, this, &TurnStream::receive);
}

void TurnStream::start(const TurnSource &source, const QString &text, int timeoutMs)
{
    m_flush.stop();
    m_turn.begin(source);
    const QJsonObject input{{"type", "text"}, {"text", text}};
    const QJsonObject sandbox{{"type", "readOnly"}, {"networkAccess", false}};
    const QJsonObject params{{"threadId", source.threadId}, {"input", QJsonArray{input}},
                             {"approvalPolicy", "never"}, {"sandboxPolicy", sandbox}};
    m_rpc.request("turn/start", params, timeoutMs,
                  [this, source](const QJsonObject &result) {
                      if (source == m_turn.source())
                          snapshot(source, result.value("turn").toObject(), "turn/start");
                  },
                  [this, source](AppServerRpc::Failure reason) {
                      m_turn.reject(source, reason == AppServerRpc::Failure::Timeout
                                                ? Issue::SendTimeout : Issue::SendRejected);
                  });
}

void TurnStream::snapshot(const TurnSource &source, const QJsonObject &object, const QString &method)
{
    const bool reply = method == "turn/start";
    const auto decoded = decodeTurn(object);
    if (!decoded || (!reply && decoded->event.terminal() != (method == "turn/completed"))) {
        emit invalidMessage();
        if (reply)
            m_turn.reject(source, Issue::InvalidTurn);
        return;
    }
    if (decoded->damaged)
        emit invalidMessage();
    for (const auto &item : decoded->event.items)
        if (item.kind == ItemKind::Unknown)
            emit unknownItem();
    if (reply)
        m_turn.confirm(source, decoded->event);
    else
        m_turn.receive(source, decoded->event);
}

void TurnStream::receive(const QString &method, const QJsonObject &params)
{
    if (!active() || (method != "turn/started" && method != "turn/completed"
                      && method != "item/started" && method != "item/completed"
                      && method != "item/agentMessage/delta"))
        return;
    const auto threadId = params.value("threadId").toString();
    if (!AppServerRpc::isIdentifier(threadId)) {
        emit invalidMessage();
        return;
    }
    const auto source = m_turn.source();
    if (threadId != source.threadId)
        return;
    if (method == "turn/started" || method == "turn/completed") {
        snapshot(source, params.value("turn").toObject(), method);
        return;
    }
    const auto turnId = params.value("turnId").toString();
    if (!AppServerRpc::isIdentifier(turnId)) {
        emit invalidMessage();
        return;
    }
    if (!m_turn.id().isEmpty() && turnId != m_turn.id())
        return;
    using Type = TurnEvent::Type;
    if (method == "item/agentMessage/delta") {
        const auto id = params.value("itemId").toString();
        const auto delta = params.value("delta");
        if (!AppServerRpc::isIdentifier(id) || !delta.isString()) {
            emit invalidMessage();
            return;
        }
        m_turn.receive(source, {Type::Delta, turnId,
                                {{id, ItemKind::Agent, ItemStatus::Running, delta.toString()}}});
        return;
    }
    const bool start = method == "item/started";
    const auto item = decodeItem(params.value("item").toObject(),
                                 start ? ItemStatus::Running : ItemStatus::Completed);
    if (!item) {
        emit invalidMessage();
        return;
    }
    if (item->kind == ItemKind::Unknown)
        emit unknownItem();
    m_turn.receive(source, {start ? Type::Started : Type::Final, turnId, {*item}});
}

void TurnStream::reset()
{
    m_flush.stop();
    m_turn.reset();
}

} // namespace relay
