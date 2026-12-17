#pragma once

#include "Turn.h"

#include <QJsonObject>

#include <optional>

namespace relay {

// The same item decoder serves individual notifications and snapshots.
std::optional<TurnItem> decodeItem(const QJsonObject &object, ItemStatus status);

struct Snapshot {
    TurnEvent event;
    bool damaged = false;
};

std::optional<Snapshot> decodeTurn(const QJsonObject &turn);

} // namespace relay
