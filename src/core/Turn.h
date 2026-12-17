#pragma once

#include "TurnUpdate.h"

#include <QHash>
#include <QObject>

namespace relay {

// Decoders extract only user/assistant text. Other kinds keep a safe slot.
// A snapshot's order is authoritative only when it covers every known item.
struct TurnItem {
    QString id;
    ItemKind kind;
    ItemStatus status;
    QString text = {};
};

struct TurnEvent {
    enum class Type { Started, Delta, Final, Snapshot };
    Type type;
    QString turnId;
    QList<TurnItem> items;
    TurnStatus status = TurnStatus::InProgress;
    bool full = false;

    bool terminal() const { return status != TurnStatus::InProgress; }
};

// One reducer per submission. No clock, process, wire data or window is required.
class Turn final : public QObject
{
    Q_OBJECT

public:
    using QObject::QObject;

    void begin(const TurnSource &source);
    void confirm(const TurnSource &source, const TurnEvent &reply);
    void receive(const TurnSource &source, const TurnEvent &event);
    void reject(const TurnSource &source, Issue issue);
    void flush();
    void reset();

    bool active() const { return m_source.request != 0; }
    TurnPhase phase() const;
    const TurnSource &source() const { return m_source; }
    const QString &id() const { return m_id; }

signals:
    void updated(const TurnUpdate &update);
    void pending();
    void invalidMessage();

private:
    struct Entry {
        ItemInfo info{};
        QString text;
        qsizetype published = 0;
        bool dirty = false;
        bool replace = false;
    };
    struct Items {
        QHash<QString, Entry> entries;
        QStringList order;
        qsizetype textSize = 0;
        bool reordered = false;
        bool changed = false;

        enum class Coverage { Conflict, Partial, Full };
        Coverage coverage(const TurnEvent &event) const;
        void applyOrder(const TurnEvent &event);
    };

    void dispatch(const TurnEvent &event);
    void complete(const TurnEvent &event, const TurnEvent *reply = nullptr);
    enum class Merge { Applied, Ordered, Stopped };
    enum class Mode { Live, Completion, FillGaps };
    Merge merge(Items &items, const TurnEvent &event, Mode mode);
    bool checkSize(qsizetype size);
    TurnIndex index(TurnStatus status);
    void finish(TurnStatus status, Issue issue = Issue::None);

    TurnSource m_source;
    QString m_id;
    quint64 m_revision = 0;
    bool m_uncertain = false;
    QList<TurnEvent> m_early;
    qsizetype m_earlyCount = 0;
    qsizetype m_earlySize = 0;
    Items m_items;
};

} // namespace relay
