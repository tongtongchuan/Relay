#include "store.h"
#include <QFutureWatcher>
#include <QScopeGuard>
#include <QSqlError>
#include <QUuid>
#include <QtConcurrentRun>

namespace {
struct Result {
    QVariantList rows;
    QString error;
};

// One hit per conversation, ordered by its last activity. Match the displayed
// text, including the current translations of the offline examples.
Result matches(const QSqlDatabase &db, const QString &term, const QVariantList &sessions,
               const std::atomic_bool &cancelled) {
    QSqlQuery recent(db);
    recent.setForwardOnly(true);
    if (!recent.prepare("SELECT id,body,sample FROM messages WHERE session=? ORDER BY id DESC"))
        return {{}, recent.lastError().text()};
    QVariantList results;
    for (const auto &session : sessions) {
        if (cancelled)
            return {};
        auto row = session.toMap();
        const QString title = row["title"].toString() + " " + row["name"].toString() + " " + row["agent"].toString();
        recent.bindValue(0, row["id"]);
        if (!recent.exec())
            return {{}, recent.lastError().text()};
        while (recent.next()) {
            if (cancelled)
                return {};
            auto body = recent.value(1).toString();
            if (recent.value(2).toBool())
                body = Store::tr(body.toUtf8().constData());
            const auto pos = body.indexOf(term, 0, Qt::CaseInsensitive);
            if (pos >= 0) {
                row["matchId"] = recent.value(0);
                row["matchOffset"] = pos;
                row["excerpt"] = body.mid(qMax<qsizetype>(0, pos - 28), 130).simplified();
                break;
            }
        }
        recent.finish();
        if (row.contains("matchId") || title.contains(term, Qt::CaseInsensitive))
            results.append(row);
        if (results.size() == 200)
            break;
    }
    return {results, {}};
}
}

void Store::search(const QString &term, bool demo) {
    if (cancellation)
        cancellation->store(true);
    cancellation = std::make_shared<std::atomic_bool>(false);
    auto snapshot = sessions();
    snapshot.removeIf([demo](const QVariant &row) {
        return row.toMap().value("demo").toBool() != demo;
    });
    if (term.isEmpty()) {
        emit historyReady(snapshot);
        return;
    }
    const auto publish = [this, token = cancellation](const Result &result) {
        if (token->load())
            return;
        if (!result.error.isEmpty())
            emit failure(result.error);
        emit historyReady(result.rows);
    };
    // A :memory: SQLite database belongs to one connection. Disk-backed
    // workspaces can be searched on a separate read-only worker connection.
    const auto path = db.databaseName();
    if (path == ":memory:") {
        publish(matches(db, term, snapshot, *cancellation));
        return;
    }
    auto *watcher = new QFutureWatcher<Result>(this);
    connect(watcher, &QFutureWatcher<Result>::finished, this, [watcher, publish] {
        watcher->deleteLater();
        publish(watcher->result());
    });
    watcher->setFuture(QtConcurrent::run([path, term, snapshot, token = cancellation]() -> Result {
        const auto name = QUuid::createUuid().toString();
        const auto cleanup = qScopeGuard([name] { QSqlDatabase::removeDatabase(name); });
        auto db = QSqlDatabase::addDatabase("QSQLITE", name);
        db.setConnectOptions("QSQLITE_OPEN_READONLY;QSQLITE_BUSY_TIMEOUT=500");
        db.setDatabaseName(path);
        if (!db.open())
            return {{}, db.lastError().text()};
        return matches(db, term, snapshot, *token);
    }));
}
