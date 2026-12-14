#include "messages.h"
#include <QDateTime>

enum Role { Kind = Qt::UserRole + 1, Body, Details, State, Stamp, Matched, MatchOffset };

QHash<int, QByteArray> Messages::roleNames() const {
    return {{Kind, "kind"}, {Body, "body"}, {Details, "details"}, {State, "statusText"},
            {Stamp, "stamp"}, {Matched, "matched"}, {MatchOffset, "matchOffset"}};
}

int Messages::rowCount(const QModelIndex &parent) const {
    return parent.isValid() ? 0 : rows.size();
}

QVariant Messages::data(const QModelIndex &index, int role) const {
    if (!index.isValid() || index.row() >= rows.size())
        return {};
    const auto &msg = rows.at(index.row());
    switch (role) {
    case Kind: return msg.kind;
    case Body: return msg.body;
    case Details: return msg.details;
    case State: return msg.state;
    case Stamp: return QDateTime::fromMSecsSinceEpoch(msg.time).toString("HH:mm");
    case Matched: return index.row() == match;
    case MatchOffset: return index.row() == match ? offset : 0;
    default: return {};
    }
}

std::optional<Messages::Page> Messages::page(qint64 session, qint64 edge, bool forward) const {
    constexpr int pageSize = 80;
    bool ok = false;
    auto items = store.history(session, edge, pageSize + 1, forward, &ok);
    if (!ok)
        return std::nullopt;
    const bool more = items.size() > pageSize;
    if (more)
        items.removeAt(forward ? items.size() - 1 : 0);
    return Page{std::move(items), more};
}

void Messages::select(qint64 session, qint64 message, int position) {
    // Read both halves of a search result before replacing the visible window.
    auto first = page(session, message ? message + 1 : 0, false);
    std::optional<Page> rest = Page{};
    int hit = -1;
    if (first && message) {
        if (!first->items.isEmpty() && first->items.last().id == message) {
            hit = first->items.size() - 1;
            rest = page(session, message, true);
        } else {
            first = page(session, 0, false);
        }
    }
    pendingLatest = false;
    if (!first || !rest) {
        pendingLatest = !message;
        if (session == selected)
            return;
        // Do not display another session's rows if the first load is blocked.
        first = Page{};
        rest = Page{};
        hit = -1;
    }

    beginResetModel();
    selected = session;
    offset = position;
    match = hit;
    before = first->more;
    after = rest->more;
    rows = std::move(first->items);
    rows.append(rest->items);
    endResetModel();
    emit windowChanged();
    if (match < 0)
        emit tailChanged();
}

void Messages::latest() {
    select(selected);
    if (!pendingLatest)
        emit latestLoaded();
}

void Messages::retryLatest() {
    if (pendingLatest)
        latest();
}

void Messages::retranslate() {
    auto stored = rows.size();
    while (stored && rows.at(stored - 1).id < 0)
        --stored;
    if (!stored)
        return;
    const auto refreshed = store.history(selected, rows.at(stored - 1).id + 1, stored);
    for (int i = 0; i < refreshed.size() && i < rows.size(); ++i) {
        if (rows[i].id == refreshed[i].id && rows[i].body != refreshed[i].body) {
            rows[i].body = refreshed[i].body;
            emit dataChanged(index(i), index(i), {Body});
        }
    }
    emit windowChanged();
}

int Messages::earlier() {
    if (!before || rows.isEmpty())
        return 0;
    const auto loaded = page(selected, rows.first().id, false);
    if (!loaded)
        return 0;
    pendingLatest = false;
    before = loaded->more;
    const auto &items = loaded->items;
    if (!items.isEmpty()) {
        beginInsertRows({}, 0, items.size() - 1);
        rows = items + rows;
        if (match >= 0)
            match += items.size();
        endInsertRows();
    }
    emit windowChanged();
    return items.size();
}

void Messages::later() {
    if (!after || rows.isEmpty())
        return;
    const auto loaded = page(selected, rows.last().id, true);
    if (!loaded)
        return;
    pendingLatest = false;
    after = loaded->more;
    const auto &items = loaded->items;
    if (!items.isEmpty()) {
        beginInsertRows({}, rows.size(), rows.size() + items.size() - 1);
        rows.append(items);
        endInsertRows();
    }
    emit windowChanged();
}

void Messages::append(const Message &msg) {
    if (after)
        return;
    beginInsertRows({}, rows.size(), rows.size());
    rows.append(msg);
    endInsertRows();
    emit tailChanged();
}

void Messages::assigned(qint64 temporary, qint64 durable) {
    for (auto it = rows.rbegin(); it != rows.rend(); ++it) {
        if (it->id == temporary) {
            it->id = durable;
            return;
        }
    }
}

bool Messages::change(const Message &msg) {
    for (int i = rows.size() - 1; i >= 0; --i) {
        const auto &old = rows.at(i);
        if (old.id == msg.id) {
            if (old.body == msg.body && old.details == msg.details && old.state == msg.state)
                return true;
            rows[i] = msg;
            emit dataChanged(index(i), index(i), {Body, Details, State});
            emit tailChanged();
            return true;
        }
    }
    return false;
}
