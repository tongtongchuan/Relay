#include "TurnDecoder.h"
#include "AppServerRpc.h"

#include <QJsonArray>

namespace relay {

std::optional<TurnItem> decodeItem(const QJsonObject &object, ItemStatus status)
{
    const auto type = object.value("type").toString();
    const auto id = object.value("id").toString();
    if (!AppServerRpc::isIdentifier(type) || !AppServerRpc::isIdentifier(id))
        return std::nullopt;

    if (type == "agentMessage") {
        const auto text = object.value("text");
        if (!text.isString())
            return std::nullopt;
        return TurnItem{id, ItemKind::Agent, status, text.toString()};
    }
    if (type == "userMessage") {
        QString text;
        for (const auto &input : object.value("content").toArray()) {
            const auto part = input.toObject();
            if (part.value("type") == "text")
                text += part.value("text").toString();
        }
        return TurnItem{id, ItemKind::User, status, text};
    }

    // Defer command and tool rendering. Never retain arbitrary provider output.
    ItemKind kind = ItemKind::Unknown;
    if (type == "commandExecution")
        kind = ItemKind::Command;
    else if (type == "fileChange")
        kind = ItemKind::FileChange;
    else if (type == "plan")
        kind = ItemKind::Plan;
    else if (type == "functionCallOutput" || type == "mcpToolCall" || type == "dynamicToolCall"
             || type == "collabAgentToolCall" || type == "webSearch")
        kind = ItemKind::Tool;
    if (kind != ItemKind::Unknown) {
        const auto reported = object.value("status");
        if (reported == "inProgress")
            status = ItemStatus::Running;
        else if (reported == "failed")
            status = ItemStatus::Failed;
        else if (reported == "interrupted")
            status = ItemStatus::Interrupted;
        else if (reported == "declined")
            status = ItemStatus::Declined;
        else if (reported == "completed")
            status = ItemStatus::Completed;
    }
    return TurnItem{id, kind, status};
}

std::optional<Snapshot> decodeTurn(const QJsonObject &turn)
{
    using enum TurnStatus;
    const auto id = turn.value("id").toString();
    if (!AppServerRpc::isIdentifier(id))
        return std::nullopt;
    TurnEvent event{TurnEvent::Type::Snapshot, id, {}};
    const auto status = turn.value("status");
    if (status == "completed")
        event.status = Completed;
    else if (status == "failed")
        event.status = Failed;
    else if (status == "interrupted")
        event.status = Interrupted;
    else if (status != "inProgress")
        return std::nullopt;

    // The turn ID and terminal status can survive an unusable correction.
    const auto items = turn.value("items");
    if (!items.isUndefined() && !items.isArray())
        return Snapshot{event, true};
    const auto state = event.terminal() ? ItemStatus::Completed : ItemStatus::Running;
    for (const auto &value : items.toArray()) {
        const auto item = decodeItem(value.toObject(), state);
        if (!item) {
            event.items.clear();
            return Snapshot{event, true};
        }
        event.items.append(*item);
    }
    const auto view = turn.value("itemsView");
    event.full = view.isUndefined() || view == "full";
    return Snapshot{event, !event.full && view != "summary" && view != "notLoaded"};
}

} // namespace relay
