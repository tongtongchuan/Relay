#include "conversations.h"
#include "agents/demo/demo.h"
#include <QDateTime>
#include <utility>

Conversations::Conversations(Store &store) : store(store), timeline(store) {
    // A reset, page load or retranslation can replace live rows with older
    // SQLite values. Only the tail may acquire rows not yet assigned a DB ID.
    connect(&timeline, &Messages::windowChanged, this, [this] {
        const auto it = runs.constFind(active);
        if (it == runs.cend())
            return;
        for (const auto &msg : it->writes.messages) {
            if (!timeline.change(msg) && msg.id < 0)
                timeline.append(msg);
        }
    });
    updateTimer.setSingleShot(true);
    updateTimer.setInterval(50);
    connect(&updateTimer, &QTimer::timeout, this, &Conversations::flush);
    patchTimer.setSingleShot(true);
    patchTimer.setInterval(300);
    connect(&patchTimer, &QTimer::timeout, this, &Conversations::savePatches);
    retryTimer.setSingleShot(true);
    retryTimer.setInterval(250);
    connect(&retryTimer, &QTimer::timeout, this, &Conversations::retry);
}

Conversations::~Conversations() {
    flush();
    savePatches();
    retry();
    for (auto &run : runs) {
        if (run.adapter) {
            run.adapter->disconnect(this);
            delete run.adapter;
        }
    }
}

void Conversations::select(qint64 session, qint64 match, int offset) {
    flush();
    active = session;
    timeline.select(active, match, offset);
    const auto it = runs.constFind(active);
    if (it == runs.cend())
        return;
    if (it->writes.patch)
        emit patchChanged(active, *it->writes.patch);
    retry();
}

QVariantMap Conversations::approval(qint64 id) const {
    const auto it = runs.constFind(id);
    if (it == runs.cend() || it->approval.isEmpty())
        return {};
    if (qobject_cast<Demo *>(it->adapter))
        return Demo::testRequest();
    return it->approval;
}

quint64 Conversations::approvalRevision(qint64 session) const {
    const auto it = runs.constFind(session);
    return it == runs.cend() ? 0 : it->approvalRevision;
}

void Conversations::append(qint64 session, const Message &message) {
    if (session == active)
        timeline.append(message);
}

void Conversations::update(qint64 session, const QString &id, const QString &kind, const QString &body,
                           const QString &details, const QString &state, bool delta) {
    auto &run = runs[session];
    const int index = run.index.value(id, -1);
    if (index < 0) {
        if (kind == "assistant" && body.isEmpty())
            return;
        const int pos = run.items.size();
        if (!id.isEmpty())
            run.index.insert(id, pos);
        run.items.append({-1LL - pos, kind, body, details, state, QDateTime::currentMSecsSinceEpoch()});
        run.writes.messages.insert(pos, run.items.last());
        append(session, run.items.last());
        persist(session);
        return;
    }
    auto &existing = run.items[index];
    if (delta)
        existing.body += body;
    else if (!body.isEmpty())
        existing.body = body;
    existing.state = state;
    existing.details = details;
    run.dirty.insert(index);
    if (!updateTimer.isActive())
        updateTimer.start();
}

void Conversations::flush() {
    updateTimer.stop();
    for (auto it = runs.begin(); it != runs.end(); ++it) {
        if (it->dirty.isEmpty())
            continue;
        for (const int index : std::as_const(it->dirty)) {
            const auto &msg = it->items.at(index);
            it->writes.messages.insert(index, msg);
            if (active == it.key())
                timeline.change(msg);
        }
        it->dirty.clear();
        persist(it.key());
    }
}

void Conversations::savePatches() {
    patchTimer.stop();
    for (auto it = runs.begin(); it != runs.end(); ++it) {
        if (!it->pendingPatch)
            continue;
        it->writes.patch = std::exchange(it->pendingPatch, std::nullopt);
        emit patchChanged(it.key(), *it->writes.patch);
        persist(it.key());
    }
}

void Conversations::persist(qint64 session, bool force) {
    auto &run = runs[session];
    // On completion, flush the last text, patch, and outcome together.
    if (run.writes.empty() || (!force && (run.retrying || !run.adapter)))
        return;
    if (!store.saveTurn(session, run.writes, run.retrying)) {
        run.retrying = true;
        if (!retryTimer.isActive())
            retryTimer.start();
        return;
    }
    for (auto it = run.writes.messages.cbegin(); it != run.writes.messages.cend(); ++it) {
        auto &id = run.items[it.key()].id;
        if (id < 0) {
            if (active == session)
                timeline.assigned(id, it->id);
            id = it->id;
        }
    }
    const bool complete = run.writes.success.has_value();
    run.writes = {};
    run.retrying = false;
    if (session == active)
        timeline.retryLatest();
    if (complete) {
        runs.remove(session);
        emit changed(session);
        emit finished(session);
    }
}

void Conversations::retry() {
    retryTimer.stop();
    const auto sessions = runs.keys();
    for (const auto session : sessions) {
        if (runs.contains(session) && runs[session].retrying)
            persist(session, true);
    }
}

void Conversations::attach(Agent *adapter) {
    const auto session = active;
    adapter->setParent(this);
    runs[session].adapter = adapter;
    connect(adapter, &Agent::threadReady, this, [this, session](const QString &thread) {
        runs[session].writes.thread = thread;
        persist(session);
    });
    connect(adapter, &Agent::assistant, this, [this, session](const QString &id, const QString &text, bool done) {
        update(session, "message/" + id, "assistant", text, {}, done ? "completed" : "running", !done);
    });
    connect(adapter, &Agent::activity, this, [this, session](const QString &id, const QString &kind,
            const QString &label, const QString &details, const QString &state) {
        update(session, id.isEmpty() ? QString() : "activity/" + id, kind, label, details, state);
    });
    connect(adapter, &Agent::diff, this, [this, session](const QString &patch) {
        runs[session].pendingPatch = patch;
        if (!patchTimer.isActive())
            patchTimer.start();
    });
    connect(adapter, &Agent::approval, this, [this, session](const QVariantMap &request) {
        auto &run = runs[session];
        run.approval = request;
        // Identical cards can represent distinct requests, even within a turn.
        run.approvalRevision = ++nextApproval;
        emit changed(session);
    });
    connect(adapter, &Agent::finished, this, [this, session](const QString &error, bool stopped) {
        complete(session, error, stopped);
    });
    emit changed(session);
}

bool Conversations::start(Agent *adapter, const Turn &turn) {
    if (busy(active)) {
        delete adapter;
        return false;
    }
    if (timeline.hasLater())
        timeline.latest();
    const auto prompt = store.beginTurn(active, turn.prompt);
    if (!prompt.id) {
        delete adapter;
        return false;
    }
    append(active, prompt);
    attach(adapter);
    adapter->start(turn);
    return true;
}

void Conversations::complete(qint64 session, const QString &error, bool stopped) {
    auto &run = runs[session];
    run.adapter->disconnect(this);
    run.adapter->deleteLater();
    run.adapter = nullptr;
    run.stopping = true;
    run.approval.clear();
    for (int i = 0; i < run.items.size(); ++i) {
        auto &msg = run.items[i];
        if (msg.state == "running" || msg.state == "inProgress") {
            msg.state = stopped ? "interrupted" : error.isEmpty() ? "completed" : "failed";
            run.dirty.insert(i);
        }
    }
    flush();
    savePatches();
    if (!error.isEmpty())
        update(session, {}, "error", error, {}, {});
    else if (stopped)
        update(session, {}, "info", tr("已停止生成"), {}, {});
    run.writes.success = error.isEmpty() && !stopped;
    // Keep this turn reserved until its final reply and resume ID are durable.
    persist(session, true);
    if (busy(session))
        emit changed(session);
}

void Conversations::decide(bool accepted) {
    auto request = approval(active);
    if (!busy(active)) {
        // Older Relay releases stored the tutorial's unanswered prompt in SQLite.
        const auto record = store.session(active);
        if (!record.value("demo").toBool() || !record.value("examplePending").toBool())
            return;
        store.resolveExample(active);
        request = Demo::testRequest();
        attach(new Demo(record.value("agent").toString()));
    }
    if (request.isEmpty() || stopping(active) || (accepted && !request.value("canAccept", true).toBool()))
        return;
    runs[active].approval.clear();
    update(active, {}, "approval", accepted ? tr("已允许请求") : tr("已拒绝请求"),
           request.value("detail").toString(), accepted ? "completed" : "declined");
    emit changed(active);
    runs[active].adapter->decide(accepted);
}

void Conversations::retranslate() {
    for (const auto &run : std::as_const(runs))
        if (run.adapter)
            run.adapter->retranslate();
    flush();
    timeline.retranslate();
}

void Conversations::stop() {
    if (!busy(active) || stopping(active))
        return;
    runs[active].stopping = true;
    emit changed(active);
    runs[active].adapter->interrupt();
}

void Conversations::stopAll() {
    const auto ids = runs.keys();
    for (const auto session : ids) {
        if (busy(session) && !stopping(session)) {
            runs[session].stopping = true;
            emit changed(session);
            runs[session].adapter->interrupt();
        }
    }
}
