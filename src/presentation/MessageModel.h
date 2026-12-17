#pragma once

#include "TurnUpdate.h"

#include <QAbstractListModel>
#include <QHash>

namespace relay {

// Each row is a bounded, independently laid out block of a message.
// Item IDs are scoped to the current turn.
class MessageModel final : public QAbstractListModel
{
    Q_OBJECT
    Q_PROPERTY(bool historyTrimmed READ historyTrimmed NOTIFY historyTrimmedChanged)

public:
    using QAbstractListModel::QAbstractListModel;
    enum Role { FromUser = Qt::UserRole + 1, Body, Continuation, HasMore };

    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;
    bool historyTrimmed() const { return m_historyTrimmed; }

    void clear();
    void beginTurn(const QString &prompt, const TurnIndex &turn = {});
    void updateTurn(const TurnUpdate &update);
    const QList<TurnIndex> &turns() const { return m_turns; }
    void updateReplies(const QList<TurnUpdate::Message> &messages, const QStringList &order = {});

signals:
    void historyTrimmedChanged();

private:
    struct Block {
        bool fromUser;
        bool continuation;
        bool hasMore;
        QString body;
    };
    int lastBlock(int first) const;
    void reorderReplies(const QStringList &order);
    void replace(int first, int count, bool fromUser, QStringView text);
    void trimHistory();

    QList<TurnIndex> m_turns;
    qsizetype m_itemCount = 0;
    QList<Block> m_rows;
    QHash<QString, int> m_replyRows;
    int m_turnStart = 0;
    qsizetype m_textSize = 0;
    bool m_historyTrimmed = false;
};

} // namespace relay
