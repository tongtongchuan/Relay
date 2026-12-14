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

// Closing a tab and archiving a workspace never delete a message.
class Store : public QObject {
    Q_OBJECT
public:
    explicit Store(const QString &path);
    ~Store();
    Q_DISABLE_COPY_MOVE(Store)

    QVariantList projects() const;
    QVariantList sessions() const;
    void search(const QString &term, bool demo);
    QVariantMap session(qint64 id) const;
    qint64 initialSession(qint64 legacySelection) const;
    qint64 openProject(const QString &path, const QString &name);
    qint64 createWorkspace(qint64 project, const QString &agent, const QString &title = {},
                           const QString &directory = {});
    qint64 registerWorktree(qint64 project, const QString &directory);
    qint64 addTab(qint64 workspace, const QString &agent);
    bool select(qint64 session);
    qint64 closeTab(qint64 session);
    void rename(qint64 workspace, const QString &title);
    void pin(qint64 workspace, bool pinned);
    void setStatus(qint64 workspace, const QString &status);
    bool archive(qint64 workspace, bool archived);

    bool saveDraft(qint64 session, const QString &text);
    void configure(qint64 session, const QString &model, const QString &effort, bool writable);
    QString patch(qint64 session) const;
    void resolveExample(qint64 session);
    Message beginTurn(qint64 session, const QString &prompt);
    bool saveTurn(qint64 session, TurnChanges &changes, bool retry);
    Message addMessage(qint64 session, const QString &kind, const QString &body,
                       const QString &details = {}, const QString &state = {}, qint64 time = 0);
    QList<Message> history(qint64 session, qint64 edge, int count, bool after = false,
                           bool *ok = nullptr) const;
    static QString demoPatch();

signals:
    void failure(const QString &reason) const;
    void historyReady(const QVariantList &results);

private:
    QSqlQuery query(const QString &sql, const QVariantList &values = {}) const;
    QVariantList rows(const QString &sql, const QVariantList &values = {}) const;
    bool transaction(const std::function<void()> &operation, bool reportFailure = true);
    void setPatch(qint64 session, const QString &patch);
    void migrate();
    qint64 addProject(const QString &name, const QString &path, bool demo);
    qint64 insertWorkspace(qint64 project, const QString &title, const QString &agent,
                           const QString &directory, qint64 time);
    qint64 insertTab(qint64 workspace, const QString &agent, qint64 time);
    void examples();
    void close();
    QSqlDatabase db;
    bool ready = false;
    bool inTransaction = false;
    std::shared_ptr<std::atomic_bool> cancellation;
};
