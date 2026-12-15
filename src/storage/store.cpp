#include "store.h"
#include "workspacepath.h"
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
constexpr int schemaVersion = 3;

qint64 now() { return QDateTime::currentMSecsSinceEpoch(); }

const QString sessionColumns =
    "SELECT s.id, s.workspace, s.agent, s.updated, s.model, s.title, s.status,"
    " s.pinned, s.archived, w.name, w.path,"
    " CASE WHEN s.title IS NULL THEN EXISTS (SELECT 1 FROM sessions peer"
    " WHERE peer.workspace=s.workspace AND peer.archived=0 AND peer.id<>s.id"
    " AND peer.agent=s.agent AND peer.title IS NULL) END AS untitledPeer ";
const QString sessionTables =
    " FROM sessions s JOIN workspaces w ON w.id=s.workspace ";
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
        query("CREATE TABLE workspaces (id INTEGER PRIMARY KEY, name TEXT NOT NULL, path TEXT NOT NULL UNIQUE,"
              " selected INTEGER REFERENCES sessions(id))");
        query("CREATE TABLE sessions (id INTEGER PRIMARY KEY, workspace INTEGER NOT NULL REFERENCES workspaces(id),"
              " agent TEXT, updated INTEGER, thread TEXT, patch TEXT, draft TEXT, model TEXT, effort TEXT,"
              " writable INTEGER DEFAULT 0, title TEXT, status TEXT DEFAULT 'open',"
              " pinned INTEGER DEFAULT 0, archived INTEGER DEFAULT 0)");
        query("CREATE INDEX workspace_sessions ON sessions(workspace, archived)");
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

QString Store::sessionTitle(const QVariantMap &row) {
    const auto title = row.value("title").toString();
    if (!title.isEmpty())
        return title;
    const bool distinguish = row.value("untitledPeer").toBool() || row.value("archived").toBool();
    return distinguish ? tr("New session #%1").arg(row.value("id").toLongLong()) : tr("New session");
}

QVariantList Store::openSessions() const {
    return rows(sessionColumns + sessionTables + " WHERE s.archived=0"
                " ORDER BY w.name COLLATE NOCASE,w.id,s.pinned DESC,s.updated DESC,s.id DESC");
}

QVariantList Store::sessions() const {
    return rows(sessionColumns + sessionTables + " ORDER BY s.updated DESC,s.id DESC");
}

QVariantMap Store::session(qint64 id) const {
    auto result = rows(sessionColumns + ", s.draft, s.thread, s.effort, s.writable"
                       + sessionTables + " WHERE s.id=?", {id});
    return result.value(0).toMap();
}

qint64 Store::initialSession() const {
    auto q = query("SELECT id FROM sessions WHERE archived=0 ORDER BY"
                   " id=(SELECT value FROM state WHERE name='active') DESC, updated DESC,id DESC LIMIT 1");
    return q.next() ? q.value(0).toLongLong() : 0;
}

qint64 Store::ensureWorkspace(const QString &path) {
    auto existing = query("SELECT id FROM workspaces WHERE path=?", {path});
    if (existing.next())
        return existing.value(0).toLongLong();
    auto folders = query("SELECT id,path FROM workspaces");
    while (folders.next()) {
        if (WorkspacePath::same(path, folders.value(1).toString()))
            return folders.value(0).toLongLong();
    }
    const auto name = QFileInfo(path).fileName();
    return query("INSERT INTO workspaces(name,path) VALUES (?,?)", {name.isEmpty() ? path : name, path})
        .lastInsertId().toLongLong();
}

qint64 Store::insertSession(qint64 workspace, const QString &agent) {
    auto insert = query("INSERT INTO sessions(workspace,agent,updated)"
                        " SELECT id,?,? FROM workspaces WHERE id=?", {agent, now(), workspace});
    if (insert.numRowsAffected() != 1)
        return 0;
    return insert.lastInsertId().toLongLong();
}

void Store::saveSelection(const QVariantMap &record, bool activate) {
    const auto id = record.value("id");
    query("UPDATE workspaces SET selected=? WHERE id=?", {id, record.value("workspace")});
    if (activate)
        query("INSERT OR REPLACE INTO state(name,value) VALUES('active',?)", {id});
}

QVariantMap Store::changeSelection(const std::function<qint64()> &choose) {
    // A failed selection must also roll back session creation or archival.
    QVariantMap record;
    const bool ok = transaction([&] {
        const auto id = choose();
        record = session(id);
        if (record.isEmpty())
            return;
        if (record.value("archived").toBool()) {
            query("UPDATE sessions SET archived=0 WHERE id=?", {id});
            record["archived"] = false;
        }
        saveSelection(record, true);
    });
    return ok ? record : QVariantMap{};
}

QVariantMap Store::openWorkspace(const QString &path) {
    return changeSelection([&] {
        const auto workspace = ensureWorkspace(path);
        auto selected = query("SELECT selected FROM workspaces WHERE id=?", {workspace});
        if (selected.next() && !selected.isNull(0))
            return selected.value(0).toLongLong();
        return insertSession(workspace, "Codex");
    });
}

QVariantMap Store::registerWorktree(const QString &path, bool activate) {
    // A freshly created checkout must never resume an agent from an earlier use of this path.
    QVariantMap record;
    const bool ok = transaction([&] {
        const auto workspace = ensureWorkspace(path);
        // A previously opened subfolder is a workspace in its own right. Retire
        // its selection too, even if the new checkout omits that subfolder.
        const auto folders = rows("SELECT id,path FROM workspaces");
        for (const auto &entry : folders) {
            const auto folder = entry.toMap();
            const auto previous = folder.value("path").toString();
            if (!WorkspacePath::contains(path, previous))
                continue;
            const auto id = folder.value("id").toLongLong();
            query("UPDATE workspaces SET selected=NULL WHERE id=?", {id});
            query("UPDATE sessions SET archived=1 WHERE workspace=? AND archived=0", {id});
            if (id != workspace && WorkspacePath::same(path, previous)) {
                // Consolidate old spellings without losing transcripts or drafts.
                query("UPDATE sessions SET workspace=? WHERE workspace=?", {workspace, id});
                query("DELETE FROM workspaces WHERE id=?", {id});
            }
        }
        query("UPDATE workspaces SET name=?,path=? WHERE id=? AND path<>?",
              {QFileInfo(path).fileName(), path, workspace, path});
        record = session(insertSession(workspace, "Codex"));
        saveSelection(record, activate);
    }, false); // The workbench reports the recovery path and retries this transaction.
    return ok ? record : QVariantMap{};
}

QVariantMap Store::newSession(qint64 workspace, const QString &agent) {
    return changeSelection([&] { return insertSession(workspace, agent); });
}

QVariantMap Store::select(qint64 session) {
    return changeSelection([session] { return session; });
}

void Store::pin(qint64 session, bool pinned) {
    query("UPDATE sessions SET pinned=? WHERE id=?", {pinned, session});
}

void Store::rename(qint64 session, const QString &title) {
    query("UPDATE sessions SET title=? WHERE id=?", {title, session});
}

void Store::setStatus(qint64 session, const QString &status) {
    query("UPDATE sessions SET status=? WHERE id=?", {status, session});
}

QVariantMap Store::archive(qint64 session, const std::function<bool(const QString &)> &canCreate) {
    return changeSelection([&]() -> qint64 {
        auto current = query("SELECT s.workspace,w.path FROM sessions s JOIN workspaces w ON w.id=s.workspace"
                             " WHERE s.id=?", {session});
        if (!current.next())
            return 0;
        const auto workspace = current.value(0).toLongLong();
        // Decide whether a replacement is needed under the same write lock as
        // the archive. A blocked creation must leave the active session intact.
        auto sibling = query("SELECT id FROM sessions WHERE workspace=? AND archived=0 AND id<>?"
                             " ORDER BY updated DESC,id DESC LIMIT 1", {workspace, session});
        auto next = sibling.next() ? sibling.value(0).toLongLong() : 0;
        if (!next) {
            auto other = query("SELECT s.id FROM workspaces w JOIN sessions s ON w.selected=s.id"
                               " WHERE w.id<>? AND s.archived=0 ORDER BY s.updated DESC,s.id DESC LIMIT 1", {workspace});
            if (other.next())
                next = other.value(0).toLongLong();
            else if (!canCreate(current.value(1).toString()))
                return 0;
        }
        query("UPDATE sessions SET archived=1 WHERE id=?", {session});
        query("UPDATE workspaces SET selected=NULL WHERE id=? AND selected=?", {workspace, session});
        return next ? next : insertSession(workspace, "Codex");
    });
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
        query("UPDATE sessions SET status='open',title=COALESCE(NULLIF(title,''),?),updated=?,draft=NULL"
              " WHERE id=?", {prompt.simplified().left(64), now(), session});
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
                query("UPDATE sessions SET status='review' WHERE status='open' AND id=?", {session});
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
