#include "workbench.h"
#include "rendering/diff/review.h"
#include "rendering/markdown/transcript.h"
#include "storage/workspacepath.h"
#include <QClipboard>
#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QGuiApplication>
#include <algorithm>

Workbench::Workbench(const QString &database, QObject *parent)
    : QObject(parent), store(database), conversations(store), agents(database != ":memory:") {
    connect(&store, &Store::failure, this, [this](const QString &reason) {
        showNotice(QT_TR_NOOP("Could not access local history. %1"), reason);
    }, Qt::QueuedConnection);
    connect(&store, &Store::historyReady, this, [this](const QVariantList &rows) {
        QVariantList results;
        results.reserve(rows.size());
        for (const auto &row : rows)
            results.append(describe(row.toMap()));
        emit historyReady(results);
    });
    draftTimer.setSingleShot(true);
    connect(&draftTimer, &QTimer::timeout, this, &Workbench::persistDraft);
    connect(&dateTimer, &QTimer::timeout, this, &Workbench::refreshNavigation);
    dateTimer.start(60000);
    connect(&repo, &Repository::notice, this, [this](const UiText &text) { publishNotice(text); });
    connect(&repo, &Repository::worktreeCreated, this, &Workbench::worktreeCreated);
    worktreeTimer.setInterval(500);
    connect(&worktreeTimer, &QTimer::timeout, this, &Workbench::retryWorktrees);
    connect(&conversations, &Conversations::changed, this, &Workbench::refresh);
    connect(&sessionDiff, &SessionDiff::updated, this, &Workbench::changesChanged);
    connect(&conversations, &Conversations::patchChanged, this, [this](qint64 id, const QString &patch) {
        if (id == active)
            sessionDiff.set(id, patch);
    });
    connect(&conversations, &Conversations::finished, this, [this](qint64 id) {
        if (!directory().isEmpty() && store.session(id).value("path") == directory())
            repo.refresh();
    });
    select(store.initialSession());
}

Workbench::~Workbench() {
    conversations.disconnect(this);
    persistDraft();
}

QString Workbench::relativeTime(qint64 stamp) const {
    const auto minutes = (QDateTime::currentMSecsSinceEpoch() - stamp) / 60000;
    if (minutes < 1)
        return tr("now");
    if (minutes < 60)
        return tr("%1m").arg(minutes);
    if (minutes < 1440)
        return tr("%1h").arg(minutes / 60);
    if (minutes < 2880)
        return tr("Yesterday");
    return QDateTime::fromMSecsSinceEpoch(stamp).toString("MM/dd");
}

QVariantMap Workbench::describe(QVariantMap row) const {
    const auto id = row.value("id").toLongLong();
    const auto approval = conversations.approval(id);
    row["waiting"] = !approval.isEmpty();
    row["approval"] = approval;
    row["busy"] = conversations.busy(id);
    row["stopping"] = conversations.stopping(id);
    row["saving"] = conversations.saving(id);
    row["updated"] = relativeTime(row.value("updated").toLongLong());
    row["title"] = Store::sessionTitle(row);
    return row;
}

QVariantMap Workbench::current() const {
    if (!active)
        return {};
    auto result = describe(record);
    result["draft"] = draft;
    result["approvalRevision"] = conversations.approvalRevision(active);
    return result;
}

QString Workbench::directory() const {
    return record.value("path").toString();
}

bool Workbench::prepareClose() {
    if (!persistDraft())
        return false;
    retryWorktrees();
    if (pendingWorktrees.isEmpty())
        return true;
    reportPendingWorktree(pendingWorktrees.firstKey());
    return false;
}

void Workbench::refreshNavigation() {
    const auto rows = store.openSessions();
    // Keep the previous navigation if SQLite is temporarily unreadable.
    if (active && rows.isEmpty())
        return;
    workspaceList.clear();
    sessionList.clear();
    // The store groups rows by folder, with pinned sessions first in each group.
    for (qsizetype i = 0; i < rows.size();) {
        const auto first = rows.at(i).toMap();
        const auto id = first.value("workspace").toLongLong();
        QVariantList sessions;
        bool busy = false, waiting = false;
        while (i < rows.size() && rows.at(i).toMap().value("workspace").toLongLong() == id) {
            const auto entry = describe(rows.at(i++).toMap());
            busy |= entry.value("busy").toBool();
            waiting |= entry.value("waiting").toBool();
            sessions.append(entry);
        }
        workspaceList.append(QVariantMap{{"id", id}, {"name", first.value("name")}, {"path", first.value("path")},
                                         {"sessions", sessions}, {"busy", busy}, {"waiting", waiting}});
        if (id == workspace)
            sessionList = sessions;
    }
    emit navigationChanged();
}

void Workbench::refresh(qint64 session) {
    if (session == active) {
        const auto current = store.session(active);
        if (!current.isEmpty())
            record = current;
        emit currentChanged();
    }
    refreshNavigation();
}

QString Workbench::noticeText() const {
    const auto text = lastNotice.message();
    return noticeDiagnostic.isEmpty() ? text : text + '\n' + noticeDiagnostic.message();
}

void Workbench::publishNotice(const UiText &text, const UiText &diagnostic) {
    lastNotice = text;
    noticeDiagnostic = diagnostic;
    emit noticeTextChanged();
    emit notice(noticeText());
}

void Workbench::retranslate() {
    if (lastNotice.source || noticeDiagnostic.source)
        emit noticeTextChanged();
    repo.retranslate();
    conversations.retranslate();
    refresh(active);
}

void Workbench::select(qint64 session, qint64 match, int offset) {
    if (session && persistDraft())
        activate(store.select(session), match, offset);
}

void Workbench::activate(QVariantMap snapshot, qint64 match, int offset) {
    if (snapshot.isEmpty())
        return;
    active = snapshot.value("id").toLongLong();
    workspace = snapshot.value("workspace").toLongLong();
    record = std::move(snapshot);
    draft = record.value("draft").toString();
    if (repo.directory() != directory())
        repo.open(directory());
    emit currentChanged();
    refreshNavigation();
    sessionDiff.set(active, store.patch(active));
    conversations.select(active, match, offset);
    emit selected();
}

void Workbench::newSession(qint64 target, const QString &agent) {
    if (!pendingWorktrees.isEmpty() || !repo.worktreeTarget().isEmpty()) {
        const auto folder = std::find_if(workspaceList.cbegin(), workspaceList.cend(), [target](const QVariant &entry) {
            return entry.toMap().value("id").toLongLong() == target;
        });
        if (folder == workspaceList.cend() || reportPendingWorktree(folder->toMap().value("path").toString()))
            return;
    }
    if (target && Profiles::supports(agent) && persistDraft())
        activate(store.newSession(target, agent));
}

void Workbench::openWorkspace(const QUrl &folder) {
    const QFileInfo info(folder.toLocalFile());
    const auto path = info.canonicalFilePath();
    if (!folder.isLocalFile() || path.isEmpty() || !info.isDir() || !info.isReadable()) {
        showNotice(QT_TR_NOOP("Select an accessible local folder."));
        return;
    }
    if (!pendingWorktrees.isEmpty() && pendingWorktrees.contains(pendingWorktreeFor(path)))
        retryWorktrees();
    if (reportPendingWorktree(path))
        return;
    if (persistDraft())
        activate(store.openWorkspace(path));
}

qint64 Workbench::registerWorktree(const QString &path) {
    // A checkout can reuse a path that still has live turns or a foreground draft.
    // Keep those turns reachable until their approvals and writes have finished.
    for (const auto &entry : workspaceList) {
        const auto folder = entry.toMap();
        if (folder.value("busy").toBool() && WorkspacePath::contains(path, folder.value("path").toString()))
            return 0;
    }
    const bool replacingCurrent = WorkspacePath::contains(path, directory());
    if (replacingCurrent && !persistDraft())
        return 0;
    auto snapshot = store.registerWorktree(path, replacingCurrent);
    const auto session = snapshot.value("id").toLongLong();
    if (session) {
        if (replacingCurrent)
            activate(std::move(snapshot));
        else
            refreshNavigation();
    }
    return session;
}

void Workbench::worktreeCreated(const QString &path, const UiText &error) {
    const auto session = registerWorktree(path);
    if (!session) {
        pendingWorktrees.insert(path, error);
        worktreeTimer.start();
    }
    // Only a successful Git command should close the dialog or change folders.
    if (error.isEmpty())
        emit worktreeFinished(session);
    if (!session)
        reportPendingWorktree(path);
    else if (!error.isEmpty())
        publishNotice(error);
    else if (active != session)
        showNotice(QT_TR_NOOP("Added worktree %1"), QDir::toNativeSeparators(path));
}

QString Workbench::pendingWorktreeFor(const QString &path) const {
    for (auto it = pendingWorktrees.cbegin(); it != pendingWorktrees.cend(); ++it) {
        if (WorkspacePath::contains(it.key(), path))
            return it.key();
    }
    const auto target = repo.worktreeTarget();
    return WorkspacePath::contains(target, path, WorkspacePath::Target::Creating) ? target : QString{};
}

bool Workbench::reportPendingWorktree(const QString &path) {
    const auto root = pendingWorktreeFor(path);
    if (root.isEmpty())
        return false;
    const auto pending = pendingWorktrees.constFind(root);
    if (pending != pendingWorktrees.cend()) {
        showNotice(QT_TR_NOOP("Worktree created at %1. Relay is retrying the workspace save. Keep this window open until it finishes."),
                   QDir::toNativeSeparators(root), pending.value());
    } else {
        showNotice(QT_TR_NOOP("Wait for Git to finish creating the worktree at %1."), QDir::toNativeSeparators(root));
    }
    return true;
}

void Workbench::retryWorktrees() {
    // Git left a checkout on disk. Retry registration without running Git again.
    for (const auto &path : pendingWorktrees.keys()) {
        if (!registerWorktree(path))
            continue;
        const auto error = pendingWorktrees.take(path);
        showNotice(QT_TR_NOOP("Added worktree %1"), QDir::toNativeSeparators(path), error);
    }
    if (pendingWorktrees.isEmpty())
        worktreeTimer.stop();
}

void Workbench::showFolder() {
    if (directory().isEmpty() || !QDir(directory()).exists() ||
        !QDesktopServices::openUrl(QUrl::fromLocalFile(directory())))
        showNotice(QT_TR_NOOP("Could not open the workspace folder."));
}

void Workbench::rename(const QString &title) {
    if (title.simplified().isEmpty())
        return;
    store.rename(active, title.simplified().left(96));
    refresh(active);
}

void Workbench::pin(bool pinned) {
    store.pin(active, pinned);
    refresh(active);
}

void Workbench::markDone(bool done) {
    store.setStatus(active, done ? "done" : "open");
    refresh(active);
}

void Workbench::archive() {
    if (conversations.busy(active)) {
        showNotice(QT_TR_NOOP("Finish the task or respond to the pending approval first."));
        return;
    }
    if (!active || !persistDraft())
        return;
    QString blocked;
    auto next = store.archive(active, [&](const QString &path) {
        blocked = pendingWorktreeFor(path);
        return blocked.isEmpty();
    });
    if (!blocked.isEmpty()) {
        reportPendingWorktree(blocked);
    } else if (!next.isEmpty()) {
        activate(std::move(next));
        showNotice(QT_TR_NOOP("Session archived. Reopen it from History."));
    }
}

void Workbench::saveDraft(const QString &text) {
    if (draft == text)
        return;
    draft = text;
    draftDirty = true;
    draftTimer.start(350);
}

bool Workbench::persistDraft() {
    if (!draftDirty)
        return true;
    draftTimer.stop();
    draftDirty = !store.saveDraft(active, draft);
    if (draftDirty)
        draftTimer.start(2500);
    return !draftDirty;
}

void Workbench::configure(const QString &model, bool writable, const QString &effort) {
    if (conversations.busy(active))
        return;
    store.configure(active, model.trimmed(), record.value("agent") == "ACP" ? QString() : effort, writable);
    refresh(active);
}

bool Workbench::send(const QString &text) {
    const auto prompt = text.trimmed();
    const auto info = current();
    if (prompt.isEmpty() || !active || conversations.busy(active) || info.value("waiting").toBool())
        return false;
    const auto name = info.value("agent").toString();
    const bool writable = info.value("writable").toBool();
    if (reportPendingWorktree(directory()))
        return false;
    if (directory().isEmpty() || !QDir(directory()).exists()) {
        showNotice(QT_TR_NOOP("The workspace folder is missing. Check the path or open another folder."));
        return false;
    }
    if (name == "ACP" && !writable) {
        showNotice(QT_TR_NOOP("Open the permissions menu and confirm that the ACP program may manage access."));
        return false;
    }
    const Turn turn{info.value("path").toString(), info.value("thread").toString(), prompt,
                    info.value("model").toString(), writable, info.value("effort").toString()};
    const auto previousDraft = draft;
    draftTimer.stop();
    draftDirty = false;
    draft.clear();
    if (!conversations.start(agents.create(name), turn)) {
        saveDraft(previousDraft);
        return false;
    }
    return true;
}

void Workbench::copy(const QString &text) {
    QGuiApplication::clipboard()->setText(text);
    showNotice(QT_TR_NOOP("Copied to clipboard"));
}

QString Workbench::highlight(const QString &line, const QString &path) const {
    return Review::highlight(line, path);
}

QString Workbench::markdown(const QString &text) const {
    return Transcript::markdown(text);
}
