#include "sessiondiff.h"
#include <QtConcurrentRun>

SessionDiff::SessionDiff() {
    connect(&worker, &QFutureWatcher<Review::Patch>::finished, this, [this] {
        running = false;
        if (generation == submitted) {
            current = worker.result();
            loading = false;
            emit updated();
        } else if (loading) {
            start();
        }
    });
}

void SessionDiff::set(qint64 session, const QString &patch) {
    if (session == target && patch == latest)
        return;
    ++generation;
    const bool switched = session != target;
    target = session;
    latest = patch;
    loading = patch.size() > 64 * 1024;
    if (!loading) {
        current = Review::Patch(patch);
    } else {
        if (switched)
            current = Review::Patch();
        if (!running)
            start();
    }
    emit updated();
}

void SessionDiff::start() {
    submitted = generation;
    running = true;
    worker.setFuture(QtConcurrent::run([text = latest] { return Review::Patch(text); }));
}
