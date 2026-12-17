#pragma once

#include "SessionState.h"

#include <QStringList>

namespace relay {

// The request identifies a submission before the server assigns a turn ID.
struct TurnSource {
    ConnectionInstance connection;
    quint64 chat = 0;
    QString threadId;
    quint64 request = 0;
    bool operator==(const TurnSource &) const = default;
};

inline TurnSource sourceOf(const SendMessage &message)
{
    return {message.connection, message.target.localId, message.target.id, message.request};
}

enum class ItemKind { User, Agent, Command, Tool, Plan, FileChange, Unknown };
enum class ItemStatus { Running, Completed, Failed, Declined, Interrupted };
enum class TurnStatus { InProgress, Completed, Failed, Interrupted, Unconfirmed };

struct ItemInfo {
    QString id;
    ItemKind kind;
    ItemStatus status;
    quint64 revision = 0;
};

// Ordered independently of presentation blocks. Only a local prompt may be
// awaiting an item ID, until the server sends the corresponding user message.
struct TurnIndex {
    TurnSource source;
    QString id;
    TurnStatus status = TurnStatus::InProgress;
    quint64 revision = 0;
    QList<ItemInfo> items;
};

struct TurnUpdate {
    enum class Kind { Accepted, Streaming, Finished, Unconfirmed };
    struct Message {
        QString id;
        QString text;
        bool append = false;
    };

    TurnIndex turn;
    Kind kind;
    QList<Message> messages = {};
    Issue error = Issue::None;
    // Visible text rows only need moving when a full snapshot corrects the order.
    QStringList replyOrder = {};
};

} // namespace relay
