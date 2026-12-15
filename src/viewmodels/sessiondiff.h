#pragma once
#include "rendering/diff/review.h"
#include <QFutureWatcher>

// Keep at most one background parse and one replacement for the visible session.
// Finishing an old parse can never replace the newly selected session.
class SessionDiff final : public QObject {
    Q_OBJECT
public:
    SessionDiff();
    void set(qint64 session, const QString &patch);
    QVariantList changes() const { return current.changes(); }
    QVariantMap inspect(const QString &path) const { return current.inspect(path); }
    bool busy() const { return loading; }
    bool limited() const { return current.limited(); }

signals:
    void updated();

private:
    void start();
    QFutureWatcher<Review::Patch> worker;
    qint64 target = 0;
    QString latest;
    Review::Patch current;
    quint64 generation = 0;
    quint64 submitted = 0;
    bool loading = false;
    bool running = false;
};
