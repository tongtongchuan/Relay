#include "repository.h"
#include "project_p.h"

#include <QFutureWatcher>
#include <QtConcurrentRun>

using Git::Action;
using Git::Request;
using Git::Result;
using Git::Snapshot;

// Serialize writes with scans. Repeated refreshes and fast file selections only
// require one pending scan and the most recent selection, never a queue of diffs.
struct Repository::State {
    explicit State(Repository &owner) : owner(owner) {
        connect(&future, &QFutureWatcher<Result>::finished, &owner, [this] { finish(); });
    }
    ~State() { cancelRead(); }

    void cancelRead() {
        if (active && current.readOnly())
            canceled->store(true);
    }

    void start(Request request) {
        const bool wasActive = active;
        active = true;
        source = generation;
        sourceDirectory = directory;
        current = std::move(request);
        if (current.action == Action::Worktree)
            worktreeTarget = view.worktreePath(current.path);
        canceled = std::make_shared<std::atomic_bool>(false);
        future.setFuture(QtConcurrent::run(Git::Project::run, directory, view, current, canceled));
        if (!wasActive)
            emit owner.busyChanged();
    }

    void advance() {
        if (scanPending) {
            scanPending = false;
            start({Action::Scan});
        } else if (inspectPending) {
            inspectPending = false;
            start({Action::Inspect, path, mode});
        } else if (active) {
            active = false;
            emit owner.busyChanged();
        }
    }

    void finish() {
        const auto result = future.result();
        if (source == generation && !canceled->load()) {
            if (current.action == Action::Scan) {
                const auto &next = result.snapshot;
                if (view.root != next.root || view.target != next.target || view.index != next.index)
                    ++commitRevision;
                view = next;
                error = result.error;
                emit owner.updated();
            } else if (current.action == Action::Inspect) {
                preview = result.preview;
                preview["path"] = path;
                preview["mode"] = mode;
                previewError = result.error;
                emit owner.previewChanged();
            } else if (!result.error.isEmpty()) {
                error = result.error;
                emit owner.updated();
                emit owner.notice(result.error);
            } else {
                owner.refresh();
                if (current.action == Action::Commit) {
                    emit owner.committed();
                    owner.showNotice(QT_TRANSLATE_NOOP("Repository", "Signed and committed the staged changes."));
                }
            }
        } else if (!current.readOnly() && result.worktree.isEmpty()) {
            if (result.error.isEmpty())
                owner.showNotice(QT_TRANSLATE_NOOP("Repository", "Git operation completed in the original workspace."));
            else
                emit owner.notice(result.error);
        }
        if (!result.worktree.isEmpty())
            emit owner.worktreeCreated(result.worktree, sourceDirectory);
        worktreeTarget.clear();
        advance();
    }

    void write(Action action, const QString &argument) {
        if (active || view.root.isEmpty()) {
            owner.showNotice(active ? QT_TRANSLATE_NOOP("Repository", "Wait for the current Git operation to finish.")
                                    : QT_TRANSLATE_NOOP("Repository", "This directory is not a Git worktree."));
            return;
        }
        start({action, argument});
    }

    Repository &owner;
    Snapshot view;
    QString directory, sourceDirectory, worktreeTarget, path, mode;
    Git::Failure error, previewError;
    QVariantMap preview;
    QFutureWatcher<Result> future;
    Git::Stop canceled;
    Request current{Action::Scan};
    quint64 generation = 0, source = 0, commitRevision = 0;
    bool active = false, scanPending = false, inspectPending = false;
};

Repository::Repository(QObject *parent) : QObject(parent), state(std::make_unique<State>(*this)) {
    connect(this, &Repository::updated, this, &Repository::errorChanged);
}
Repository::~Repository() = default;
QString Repository::directory() const { return state->directory; }
bool Repository::isGit() const { return !state->view.root.isEmpty(); }
QString Repository::branch() const { return state->view.branch; }
quint64 Repository::commitRevision() const { return state->commitRevision; }
QStringList Repository::branches() const { return state->view.branches; }
QStringList Repository::files() const { return state->view.files; }
QVariantList Repository::changes() const { return state->view.changes; }
QVariantList Repository::commits() const { return state->view.commits; }
QString Repository::error() const { return state->error.message(); }
bool Repository::busy() const { return state->active; }
QString Repository::worktreeTarget() const { return state->worktreeTarget; }
bool Repository::writing() const { return state->active && !state->current.readOnly(); }
QVariantMap Repository::preview() const {
    auto result = state->preview;
    if (!state->previewError.isEmpty())
        result["error"] = state->previewError.message();
    return result;
}

void Repository::retranslate() {
    if (state->error.source)
        emit errorChanged();
    if (state->previewError.source)
        emit previewChanged();
}

void Repository::open(const QString &directory) {
    if (state->directory == directory) {
        refresh();
        return;
    }
    ++state->generation;
    ++state->commitRevision;
    state->cancelRead();
    state->directory = directory;
    state->error = {};
    state->view = {};
    state->scanPending = false;
    inspect({}, {});
    emit updated();
    refresh();
}

void Repository::refresh() {
    if (state->directory.isEmpty())
        return;
    state->scanPending = true;
    state->inspectPending = !state->path.isEmpty();
    if (!state->active)
        state->advance();
}

void Repository::inspect(const QString &path, const QString &mode) {
    if (state->current.action == Action::Inspect)
        state->cancelRead();
    state->path = path;
    state->mode = mode;
    state->inspectPending = !path.isEmpty() && !state->directory.isEmpty();
    state->preview.clear();
    state->previewError = {};
    emit previewChanged();
    if (!state->active)
        state->advance();
}

void Repository::setStaged(const QString &path, bool staged) {
    state->write(staged ? Action::Stage : Action::Unstage, path);
}

void Repository::commit(const QString &message, quint64 reviewedRevision) {
    if (reviewedRevision != commitRevision()) {
        showNotice(QT_TR_NOOP("Staged changes or the commit target changed. Close this dialog and review again."));
        return;
    }
    state->write(Action::Commit, message);
}

void Repository::createWorktree(const QString &branch) {
    state->write(Action::Worktree, branch);
}
