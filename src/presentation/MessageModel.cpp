#include "MessageModel.h"

#include <QTextBoundaryFinder>

#include <algorithm>
#include <utility>

namespace relay {
namespace {

constexpr int MaxRows = 8192;
constexpr int MaxIndexedItems = 8192;
constexpr qsizetype MaxText = 4 * 1024 * 1024;
constexpr qsizetype MaxBlock = 2048;

qsizetype blockLength(QStringView text)
{
    if (text.size() <= MaxBlock)
        return text.size();
    // Include the next code point so the boundary at MaxBlock is meaningful.
    QTextBoundaryFinder graphemes(QTextBoundaryFinder::Grapheme, text.left(MaxBlock + 2));
    const auto prefix = text.first(MaxBlock);
    for (const auto delimiter : {u'\n', u' '}) {
        const auto end = prefix.lastIndexOf(delimiter) + 1;
        graphemes.setPosition(end);
        if (end >= MaxBlock / 2 && graphemes.isAtBoundary())
            return end;
    }
    graphemes.setPosition(MaxBlock);
    if (graphemes.isAtBoundary())
        return MaxBlock;
    const auto end = graphemes.toPreviousBoundary();
    if (end > 0)
        return end;
    // A single unbounded cluster can exceed the layout budget on its own.
    return prefix.back().isHighSurrogate() ? MaxBlock - 1 : MaxBlock;
}

} // namespace

int MessageModel::rowCount(const QModelIndex &parent) const
{
    return parent.isValid() ? 0 : int(m_rows.size());
}

QVariant MessageModel::data(const QModelIndex &index, int role) const
{
    if (!checkIndex(index, CheckIndexOption::ParentIsInvalid) || !index.isValid())
        return {};
    const auto &message = m_rows.at(index.row());
    switch (role) {
    case FromUser:
        return message.fromUser;
    case Body:
        return message.body;
    case Continuation:
        return message.continuation;
    case HasMore:
        return message.hasMore;
    default:
        return {};
    }
}

QHash<int, QByteArray> MessageModel::roleNames() const
{
    return {{FromUser, "fromUser"}, {Body, "body"}, {Continuation, "continuation"}, {HasMore, "hasMore"}};
}

void MessageModel::clear()
{
    if (m_rows.isEmpty())
        return;
    beginResetModel();
    m_rows.clear();
    m_turns.clear();
    m_itemCount = 0;
    m_replyRows.clear();
    m_turnStart = 0;
    m_textSize = 0;
    const bool trimmed = std::exchange(m_historyTrimmed, false);
    endResetModel();
    if (trimmed)
        emit historyTrimmedChanged();
}

void MessageModel::beginTurn(const QString &prompt, const TurnIndex &turn)
{
    m_turns.append(turn);
    m_itemCount += turn.items.size();
    m_replyRows.clear();
    m_turnStart = rowCount();
    replace(m_turnStart, 0, true, prompt);
    trimHistory();
}

void MessageModel::updateTurn(const TurnUpdate &update)
{
    auto &last = m_turns.last();
    m_itemCount += update.turn.items.size() - last.items.size();
    last = update.turn;
    updateReplies(update.messages, update.replyOrder);
}

int MessageModel::lastBlock(int first) const
{
    int last = first;
    while (m_rows.at(last).hasMore)
        ++last;
    return last;
}

void MessageModel::updateReplies(const QList<TurnUpdate::Message> &messages, const QStringList &order)
{
    for (const auto &[id, text, append] : messages) {
        const auto row = m_replyRows.value(id, -1);
        if (row < 0) {
            m_replyRows.insert(id, rowCount());
            replace(rowCount(), 0, false, text);
        } else if (append) {
            const int last = lastBlock(row);
            replace(last, 1, false, m_rows.at(last).body + text);
        } else {
            replace(row, lastBlock(row) - row + 1, false, text);
        }
    }
    if (!order.isEmpty())
        reorderReplies(order);
    // Growth in one correction can be offset by a later one in this batch.
    trimHistory();
}

void MessageModel::reorderReplies(const QStringList &order)
{
    int next = lastBlock(m_turnStart) + 1;
    for (const auto &id : order) {
        const int first = m_replyRows.value(id, -1);
        Q_ASSERT(first >= next);
        const int last = lastBlock(first);
        const int count = last - first + 1;
        if (first != next) {
            beginMoveRows({}, first, last, {}, next);
            std::rotate(m_rows.begin() + next, m_rows.begin() + first, m_rows.begin() + last + 1);
            for (auto &row : m_replyRows)
                if (row >= next && row < first)
                    row += count;
            m_replyRows[id] = next;
            endMoveRows();
        }
        next += count;
    }
}

void MessageModel::replace(int first, int count, bool fromUser, QStringView text)
{
    bool continuation = count && m_rows.at(first).continuation;
    QList<Block> blocks;
    m_textSize += text.size();
    do {
        const auto part = text.first(blockLength(text));
        text.slice(part.size());
        blocks.append({fromUser, continuation, !text.isEmpty(), part.toString()});
        continuation = true;
    } while (!text.isEmpty());

    const int size = int(blocks.size());
    for (int i = 0; i < count; ++i) {
        auto &old = m_rows[first + i];
        m_textSize -= old.body.size();
        if (i >= size)
            continue;
        QList<int> roles;
        if (old.body != blocks.at(i).body)
            roles.append(Body);
        if (old.hasMore != blocks.at(i).hasMore)
            roles.append(HasMore);
        if (!roles.isEmpty()) {
            old = std::move(blocks[i]);
            emit dataChanged(index(first + i), index(first + i), roles);
        }
    }
    if (size > count) {
        beginInsertRows({}, first + count, first + size - 1);
        m_rows.insert(first + count, size - count, Block{});
        for (int i = count; i < size; ++i)
            m_rows[first + i] = std::move(blocks[i]);
        endInsertRows();
    } else if (size < count) {
        beginRemoveRows({}, first + size, first + count - 1);
        m_rows.remove(first + size, count - size);
        endRemoveRows();
    }
    if (size != count) {
        for (auto &row : m_replyRows)
            if (row > first)
                row += size - count;
    }
}

void MessageModel::trimHistory()
{
    // Evict whole older turns only. The per-turn protocol limits keep the
    // current prompt and all its replies below both transcript limits.
    int remove = 0;
    while (remove < m_turnStart && (rowCount() - remove > MaxRows || m_textSize > MaxText
                                    || m_itemCount > MaxIndexedItems)) {
        m_itemCount -= m_turns.takeFirst().items.size();
        do {
            m_textSize -= m_rows.at(remove++).body.size();
        } while (remove < m_turnStart && (!m_rows.at(remove).fromUser || m_rows.at(remove).continuation));
    }
    if (!remove)
        return;
    beginRemoveRows({}, 0, remove - 1);
    m_rows.remove(0, remove);
    m_turnStart -= remove;
    for (auto &row : m_replyRows)
        row -= remove;
    endRemoveRows();
    if (!std::exchange(m_historyTrimmed, true))
        emit historyTrimmedChanged();
}

} // namespace relay
