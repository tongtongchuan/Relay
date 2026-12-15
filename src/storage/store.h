#pragma once
#include <QCoreApplication>
#include <QMap>
#include <QSqlDatabase>
#include <QSqlQuery>
#include <QVariant>
#include <functional>
#include <atomic>
#include <memory>
#include <optional>

struct Message {
    qint64 id = 0;
    QString kind;
    QString body;
    QString details;
    QString state;
    qint64 time = 0;
};

// Rows are ordered by their arrival in one turn. A new row's negative ID
// is local to the turn until the transaction assigns a durable SQLite ID.
struct TurnChanges {
    QMap<int, Message> messages;
    std::optional<QString> thread;
    std::optional<QString> patch;
    std::optional<bool> success;

    bool empty() const { return messages.isEmpty() && !thread && !patch && !success; }
};

// Archiving a session never deletes its messages.
class Store : public QObject {
    Q_OBJECT
public:
    explicit Store(const QString &path);
    ~Store();
    Q_DISABLE_COPY_MOVE(Store)

    QVariantList openSessions() const;
    static QString sessionTitle(const QVariantMap &row);
    void search(const QString &term);
    QVariantMap session(qint64 id) const;
    qint64 initialSession() const;
    QVariantMap registerWorktree(const QString &path, bool activate);
    // Return the committed selection, or an empty map if navigation failed.
    QVariantMap openWorkspace(const QString &path);
    QVariantMap newSession(qint64 workspace, const QString &agent);
    QVariantMap select(qint64 session);
    QVariantMap archive(qint64 session, const std::function<bool(const QString &)> &canCreate);
    void rename(qint64 session, const QString &title);
    void pin(qint64 session, bool pinned);
    void setStatus(qint64 session, const QString &status);

    bool saveDraft(qint64 session, const QString &text);
    void configure(qint64 session, const QString &model, const QString &effort, bool writable);
    QString patch(qint64 session) const;
    Message beginTurn(qint64 session, const QString &prompt);
    bool saveTurn(qint64 session, TurnChanges &changes, bool retry);
    Message addMessage(qint64 session, const QString &kind, const QString &body,
                       const QString &details = {}, const QString &state = {}, qint64 time = 0);
    QList<Message> history(qint64 session, qint64 edge, int count, bool after = false,
                           bool *ok = nullptr) const;

signals:
    void failure(const QString &reason) const;
    void historyReady(const QVariantList &results);

private:
    QSqlQuery query(const QString &sql, const QVariantList &values = {}) const;
    QVariantList rows(const QString &sql, const QVariantList &values = {}) const;
    bool transaction(const std::function<void()> &operation, bool reportFailure = true);
    void setPatch(qint64 session, const QString &patch);
    void initialize();
    QVariantList sessions() const;
    QVariantMap changeSelection(const std::function<qint64()> &choose);
    void saveSelection(const QVariantMap &record, bool activate);
    qint64 ensureWorkspace(const QString &path);
    qint64 insertSession(qint64 workspace, const QString &agent);
    void close();
    QSqlDatabase db;
    bool ready = false;
    bool inTransaction = false;
    std::shared_ptr<std::atomic_bool> cancellation;
};
