#pragma once

#include <QDir>
#include <QVariant>
#include <atomic>
#include <memory>

namespace Git {

// The abbreviated branch label is for display only. Detached HEADs have
// no symbolic ref and an unborn branch has no commit object yet.
struct CommitTarget {
    QByteArray ref;
    QByteArray oid;
    bool operator==(const CommitTarget &) const = default;
};

struct Snapshot {
    QString directory; // Canonical path captured by the scan that produced these rows.
    QString root;
    QString branch;
    CommitTarget target;
    QByteArray index;
    QStringList branches;
    QStringList files;
    QVariantList changes;
    QVariantList commits;

    QVariantMap change(const QString &path) const;
};

enum class Action { Scan, Inspect, Stage, Unstage, Commit, Worktree };

struct Request {
    Action action;
    QString path{};
    QString mode{};
    bool readOnly() const { return action == Action::Scan || action == Action::Inspect; }
};

// Keep Relay's source strings until display. External diagnostics have no source
// and are shown verbatim, even if they happen to match a translated message.
struct Failure {
    const char *source = nullptr;
    QString detail;
    bool isEmpty() const { return !source && detail.isEmpty(); }
    QString message() const;
};

struct Result {
    Snapshot snapshot;
    QVariantMap preview;
    Failure error;
    QString worktree;
};

using Stop = std::shared_ptr<std::atomic_bool>;

// One synchronous job on a worker thread. Its only inputs are value snapshots
// and the cancellation flag. Never capture the Repository or other GUI objects.
class Project {
public:
    static Result run(const QString &directory, const Snapshot &previous, const Request &request, Stop stop);

private:
    Project(const QString &directory, Stop stop);
    void scan(Snapshot &view);
    QVariantMap inspect(const Request &request, const QVariantMap &change) const;
    QString write(const Request &request, const Snapshot &previous) const;

    static constexpr qsizetype maxOutput = 16 * 1024 * 1024;
    static const QStringList diffFlags;

    struct Output {
        QByteArray bytes;
        int code = 0;
        bool truncated = false;
    };
    struct Options {
        bool allowFailure = false;
        bool write = false;
        bool preview = false;
        QByteArray input{};
    };

    static bool localPath(const QString &path);
    void verifyFile(const QString &path) const;
    Output git(const QStringList &args, const Options &options) const;
    QByteArray read(const QStringList &args) const { return git(args, {}).bytes; }
    QString rootPath() const;
    QString emptyTree() const;
    CommitTarget commitTarget() const;
    QByteArray stagedIndex() const;
    QByteArray readFile(const QString &path, qsizetype limit) const;
    void listFiles(Snapshot &view) const;
    bool changes(Snapshot &view, const QString &prefix) const;
    void commits(Snapshot &view) const;

    QDir dir;
    Stop canceled;
    QString program;
};

} // namespace Git
