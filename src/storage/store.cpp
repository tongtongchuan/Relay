#include "store.h"
#include <QDateTime>
#include <QFileInfo>
#include <QScopeGuard>
#include <QSqlError>
#include <QSqlRecord>
#include <QUuid>
#include <stdexcept>
#include <limits>
#include <algorithm>

namespace {
constexpr int schemaVersion = 2;

qint64 now() { return QDateTime::currentMSecsSinceEpoch(); }

const QString sessionColumns =
    "SELECT s.id, w.project, s.workspace, s.agent, s.updated, s.closed, s.model,"
    " w.title, w.status, w.pinned, w.archived, w.selected, w.directory,"
    " p.name, COALESCE(NULLIF(w.directory, ''), p.path) AS path ";
const QString sessionTables =
    " FROM sessions s JOIN workspaces w ON w.id=s.workspace JOIN projects p ON p.id=w.project ";
}

Store::Store(const QString &path) {
    db = QSqlDatabase::addDatabase("QSQLITE", QUuid::createUuid().toString());
    db.setDatabaseName(path);
    try {
        if (!db.open())
            throw std::runtime_error(db.lastError().text().toStdString());
        query("PRAGMA foreign_keys = ON");
        query("PRAGMA busy_timeout = 3000");
        transaction([this] { initialize(); });
        // GUI writes should yield quickly if another application owns the database.
        query("PRAGMA busy_timeout = 75");
        ready = true;
    } catch (...) {
        close();
        throw;
    }
}

Store::~Store() { close(); }

void Store::close() {
    if (cancellation)
        cancellation->store(true);
    const auto connection = db.connectionName();
    db.close();
    db = {};
    QSqlDatabase::removeDatabase(connection);
}

QSqlQuery Store::query(const QString &sql, const QVariantList &values) const {
    QSqlQuery q(db);
    if (q.prepare(sql)) {
        for (const auto &v : values)
            q.addBindValue(v);
        if (q.exec())
            return q;
    }
    const auto reason = q.lastError().text();
    if (!ready || inTransaction)
        throw std::runtime_error(reason.toStdString());
    emit failure(reason);
    return QSqlQuery(db);
}

QVariantList Store::rows(const QString &sql, const QVariantList &values) const {
    auto q = query(sql, values);
    const auto columns = q.record();
    QVariantList result;
    while (q.next()) {
        QVariantMap row;
        for (int i = 0; i < columns.count(); ++i)
            row.insert(columns.fieldName(i), q.value(i));
        result.append(row);
    }
    return result;
}

bool Store::transaction(const std::function<void()> &operation, bool reportFailure) {
    Q_ASSERT(!inTransaction);
    inTransaction = true;
    try {
        query("BEGIN IMMEDIATE");
        operation();
        query("COMMIT");
        inTransaction = false;
        return true;
    } catch (const std::runtime_error &error) {
        db.rollback();
        inTransaction = false;
        if (!ready)
            throw;
        if (reportFailure)
            emit failure(QString::fromUtf8(error.what()));
        return false;
    }
}

void Store::initialize() {
    auto version = query("PRAGMA user_version");
    version.next();
    const int schema = version.value(0).toInt();
    version.finish();
    // Early releases created tables without setting user_version.
    if (schema == 0 && !query("SELECT 1 FROM sqlite_master LIMIT 1").next()) {
        query("CREATE TABLE projects (id INTEGER PRIMARY KEY, name TEXT, path TEXT UNIQUE)");
        query("CREATE TABLE workspaces (id INTEGER PRIMARY KEY, project INTEGER NOT NULL REFERENCES projects(id),"
              " title TEXT, directory TEXT, selected INTEGER REFERENCES sessions(id), pinned INTEGER DEFAULT 0,"
              " archived INTEGER DEFAULT 0, status TEXT DEFAULT 'open')");
        query("CREATE TABLE sessions (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL REFERENCES workspaces(id),"
              " agent TEXT, updated INTEGER, thread TEXT, patch TEXT, draft TEXT, model TEXT, effort TEXT,"
              " writable INTEGER DEFAULT 0, closed INTEGER DEFAULT 0)");
        query("CREATE INDEX tabs ON sessions(workspace, closed)");
        query("CREATE TABLE messages (id INTEGER PRIMARY KEY, session INTEGER NOT NULL REFERENCES sessions(id),"
              " kind TEXT, body TEXT, details TEXT, state TEXT, time INTEGER)");
        query("CREATE INDEX timeline ON messages(session, id)");
        query("CREATE TABLE state (name TEXT PRIMARY KEY, value INTEGER)");
        query(QStringLiteral("PRAGMA user_version=%1").arg(schemaVersion));
    } else if (schema != schemaVersion) {
        throw std::runtime_error(tr("Incompatible workspace database.\n\n%1\n\n"
                                    "Quit Relay and back up its data folder. Move the database and any companion files "
                                    "to another folder, then restart Relay.")
                                     .arg(db.databaseName()).toStdString());
    }
    query("UPDATE messages SET state='interrupted' WHERE state='running'");
}

QVariantList Store::projects() const {
    return rows("SELECT id,name,path FROM projects ORDER BY name COLLATE NOCASE");
}

QVariantList Store::sessions() const {
    return rows(sessionColumns + sessionTables + " ORDER BY s.updated DESC,s.id ASC");
}

QVariantMap Store::session(qint64 id) const {
    auto result = rows(sessionColumns + ", s.draft, s.thread, s.effort, s.writable"
                       + sessionTables + " WHERE s.id=?", {id});
    return result.value(0).toMap();
}

qint64 Store::initialSession() const {
    auto q = query("SELECT s.id" + sessionTables +
                   " WHERE w.archived=0 AND s.closed=0 ORDER BY"
                   " s.id=(SELECT value FROM state WHERE name='active') DESC,"
                   " s.updated DESC, s.id ASC LIMIT 1");
    return q.next() ? q.value(0).toLongLong() : 0;
}

qint64 Store::openProject(const QString &path, const QString &name) {
    auto existing = query("SELECT w.selected FROM workspaces w JOIN projects p ON w.project=p.id"
                          " JOIN sessions s ON w.selected=s.id"
                          " WHERE COALESCE(NULLIF(w.directory,''),p.path)=? ORDER BY w.archived,s.updated DESC LIMIT 1",
                          {path});
    if (existing.next())
        return existing.value(0).toLongLong();
    qint64 first = 0;
    const bool ok = transaction([&] {
        auto project = query("SELECT id FROM projects WHERE path=?", {path});
        const auto id = project.next() ? project.value(0).toLongLong()
            : query("INSERT INTO projects(name,path) VALUES (?,?)", {name, path}).lastInsertId().toLongLong();
        first = insertWorkspace(id, {}, "Codex", {}, now());
    });
    return ok ? first : 0;
}

qint64 Store::insertTab(qint64 workspace, const QString &agent, qint64 time) {
    auto insert = query("INSERT INTO sessions(workspace,agent,updated)"
                        " SELECT id,?,? FROM workspaces WHERE id=?", {agent, time, workspace});
    if (insert.numRowsAffected() != 1)
        return 0;
    const auto sid = insert.lastInsertId().toLongLong();
    query("UPDATE workspaces SET selected=? WHERE id=?", {sid, workspace});
    return sid;
}

qint64 Store::insertWorkspace(qint64 project, const QString &title, const QString &agent,
                              const QString &directory, qint64 time) {
    auto insert = query("INSERT INTO workspaces(project,title,directory)"
                        " SELECT id,?,? FROM projects WHERE id=?", {title, directory, project});
    return insert.numRowsAffected() ? insertTab(insert.lastInsertId().toLongLong(), agent, time) : 0;
}

qint64 Store::createWorkspace(qint64 project, const QString &agent, const QString &title,
                              const QString &directory) {
    qint64 first = 0;
    const bool ok = transaction([&] { first = insertWorkspace(project, title, agent, directory, now()); });
    return ok ? first : 0;
}

qint64 Store::registerWorktree(qint64 project, const QString &directory) {
    qint64 tab = 0;
    const bool ok = transaction([&] {
        tab = insertWorkspace(project, QFileInfo(directory).fileName(), "Codex", directory, now());
    }, false); // The workbench reports the recovery path and retries this transaction.
    return ok ? tab : 0;
}

qint64 Store::addTab(qint64 workspace, const QString &agent) {
    qint64 tab = 0;
    const bool ok = transaction([&] { tab = insertTab(workspace, agent, now()); });
    return ok ? tab : 0;
}

bool Store::select(qint64 session) {
    return transaction([&] {
        query("UPDATE sessions SET closed=0 WHERE id=? AND closed=1", {session});
        query("UPDATE workspaces SET selected=?,archived=0 WHERE id=(SELECT workspace FROM sessions WHERE id=?)",
              {session, session});
        query("INSERT OR REPLACE INTO state(name,value) VALUES('active',?)", {session});
    });
}

qint64 Store::closeTab(qint64 session) {
    auto other = query("SELECT id,workspace FROM sessions WHERE workspace=(SELECT workspace FROM sessions WHERE id=?)"
                       " AND closed=0 AND id<>? ORDER BY updated DESC,id LIMIT 1", {session, session});
    if (!other.next())
        return 0;
    const auto replacement = other.value(0).toLongLong();
    const bool ok = transaction([&] {
        query("UPDATE sessions SET closed=1 WHERE id=?", {session});
        query("UPDATE workspaces SET selected=? WHERE id=? AND selected=?", {replacement, other.value(1), session});
    });
    return ok ? replacement : 0;
}

void Store::pin(qint64 workspace, bool pinned) {
    query("UPDATE workspaces SET pinned=? WHERE id=?", {pinned, workspace});
}

void Store::rename(qint64 workspace, const QString &title) {
    query("UPDATE workspaces SET title=? WHERE id=?", {title, workspace});
}

void Store::setStatus(qint64 workspace, const QString &status) {
    query("UPDATE workspaces SET status=? WHERE id=?", {status, workspace});
}

bool Store::archive(qint64 workspace, bool archived) {
    return query("UPDATE workspaces SET archived=? WHERE id=?", {archived, workspace}).isActive();
}

bool Store::saveDraft(qint64 session, const QString &text) {
    return query("UPDATE sessions SET draft=? WHERE id=?", {text, session}).isActive();
}

void Store::configure(qint64 session, const QString &model, const QString &effort, bool writable) {
    query("UPDATE sessions SET model=?,effort=?,writable=? WHERE id=?", {model, effort, writable, session});
}

void Store::setPatch(qint64 session, const QString &patch) {
    query("UPDATE sessions SET patch=? WHERE id=?", {patch, session});
}

QString Store::patch(qint64 session) const {
    auto q = query("SELECT patch FROM sessions WHERE id=?", {session});
    return q.next() ? q.value(0).toString() : QString();
}

Message Store::beginTurn(qint64 session, const QString &prompt) {
    Message result;
    const bool ok = transaction([&] {
        query("UPDATE workspaces SET status='open',title=COALESCE(NULLIF(title,''),?)"
              " WHERE id=(SELECT workspace FROM sessions WHERE id=?)", {prompt.simplified().left(64), session});
        query("UPDATE sessions SET updated=?,draft=NULL WHERE id=?", {now(), session});
        result = addMessage(session, "user", prompt);
    });
    return ok ? result : Message{};
}

bool Store::saveTurn(qint64 session, TurnChanges &changes, bool retry) {
    // Let the event loop schedule retries. Waiting once per streamed event
    // would block the UI and prevent the agent's stdout from being drained.
    query("PRAGMA busy_timeout = 0");
    const auto restore = qScopeGuard([this] { query("PRAGMA busy_timeout = 75"); });
    auto rows = changes.messages;
    const bool ok = transaction([&] {
        if (changes.thread)
            query("UPDATE sessions SET thread=? WHERE id=?", {*changes.thread, session});
        if (changes.patch)
            setPatch(session, *changes.patch);
        for (auto &msg : rows) {
            if (msg.id < 0) {
                msg = addMessage(session, msg.kind, msg.body, msg.details, msg.state, msg.time);
            } else {
                query("UPDATE messages SET body=?, details=?, state=? WHERE id=? AND session=?",
                      {msg.body, msg.details, msg.state, msg.id, session});
            }
        }
        if (changes.success) {
            query("UPDATE sessions SET updated=? WHERE id=?", {now(), session});
            if (*changes.success)
                query("UPDATE workspaces SET status='review' WHERE status='open' AND id="
                      "(SELECT workspace FROM sessions WHERE id=?)", {session});
        }
    }, !retry);
    // Even COMMIT can fail with a concurrent reader. Publish IDs only after it succeeds.
    if (ok)
        changes.messages = std::move(rows);
    return ok;
}

Message Store::addMessage(qint64 session, const QString &kind, const QString &body, const QString &details,
                          const QString &state, qint64 time) {
    if (!time)
        time = QDateTime::currentMSecsSinceEpoch();
    auto q = query("INSERT INTO messages(session,kind,body,details,state,time) VALUES (?,?,?,?,?,?)",
                   {session, kind, body, details, state, time});
    return {q.lastInsertId().toLongLong(), kind, body, details, state, time};
}

QList<Message> Store::history(qint64 session, qint64 edge, int count, bool after, bool *ok) const {
    const QString sql = "SELECT id,kind,body,details,state,time FROM messages WHERE session=?";
    const auto order = after ? " AND id>? ORDER BY id ASC LIMIT ?" : " AND id<? ORDER BY id DESC LIMIT ?";
    if (!edge && !after)
        edge = std::numeric_limits<qint64>::max();
    auto q = query(sql + order, {session, edge, count});
    QList<Message> result;
    while (q.next()) {
        result.append({q.value(0).toLongLong(), q.value(1).toString(), q.value(2).toString(),
                        q.value(3).toString(), q.value(4).toString(), q.value(5).toLongLong()});
    }
    const bool complete = q.isActive() && !q.lastError().isValid();
    if (ok)
        *ok = complete;
    if (!complete)
        return {};
    if (!after)
        std::reverse(result.begin(), result.end());
    return result;
}
