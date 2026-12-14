#pragma once

#include "storage/store.h"
#include <QAbstractListModel>

// The normal window ends at the newest message. A search opens a small
// window around its result, so a very old match need not load the whole tail.
class Messages final : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(bool hasEarlier READ hasEarlier NOTIFY windowChanged)
    Q_PROPERTY(bool hasLater READ hasLater NOTIFY windowChanged)
    Q_PROPERTY(int matchRow READ matchRow NOTIFY windowChanged)
public:
    explicit Messages(Store &store) : store(store) {}
    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;
    bool hasEarlier() const { return before; }
    bool hasLater() const { return after; }
    int matchRow() const { return match; }
    void select(qint64 session, qint64 message = 0, int position = 0);
    void retryLatest();
    void retranslate();
    void append(const Message &msg);
    bool change(const Message &msg);
    void assigned(qint64 temporary, qint64 durable);
    Q_INVOKABLE int earlier();
    Q_INVOKABLE void later();
    Q_INVOKABLE void latest();

signals:
    void windowChanged();
    void tailChanged();
    void latestLoaded();

private:
    struct Page {
        QList<Message> items;
        bool more = false;
    };
    std::optional<Page> page(qint64 session, qint64 edge, bool forward) const;
    Store &store;
    QList<Message> rows;
    qint64 selected = 0;
    int match = -1;
    int offset = 0;
    bool before = false;
    bool after = false;
    bool pendingLatest = false;
};
