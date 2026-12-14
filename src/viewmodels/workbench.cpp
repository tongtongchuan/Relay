#include "workbench.h"
#include "rendering/diff/review.h"
#include "rendering/markdown/transcript.h"
#include <QClipboard>
#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QGuiApplication>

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
    connect(&repo, &Repository::notice, this, &Workbench::publishNotice);
    // Git serializes writes. Capture ownership here, before the user can
    // switch projects and without inferring it from a possibly reused path.
    connect(&repo, &Repository::worktreeStarted, this, [this] {
        worktreeProject = record.value("project").toLongLong();
    });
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
    auto first = store.initialSession();
    if (!first) {
        const auto projects = store.projects();
        if (!projects.isEmpty())
            first = store.createWorkspace(projects.first().toMap().value("id").toLongLong(), "Codex");
    }
    select(first);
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
    if (row.value("title").toString().isEmpty())
        row["title"] = tr("New workspace");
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

bool Workbench::anyRunning() const {
    if (conversations.anyRunning())
        return true;
    for (const auto command : commands)
        if (command->busy())
            return true;
    return false;
}

void Workbench::stopAll() {
    conversations.stopAll();
    for (auto *job : std::as_const(commands))
        job->stop();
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
    const auto projects = store.projects();
    const auto sessions = store.sessions();
    // A live workspace always has a project and a tab. Keep the cached
    // navigation available if SQLite is temporarily unreadable.
    if (active && (projects.isEmpty() || sessions.isEmpty()))
        return;
    projectList = projects;
    tabList.clear();
    workspaceList.clear();
    QHash<qint64, int> positions;
    for (const auto &row : sessions) {
        const auto session = describe(row.toMap());
        if (session.value("closed").toBool() || session.value("archived").toBool())
            continue;
        const auto wid = session.value("workspace").toLongLong();
        if (wid == workspace)
            tabList.append(session);
        if (!positions.contains(wid)) {
            positions.insert(wid, workspaceList.size());
            auto entry = session;
            entry["busy"] = commands.contains(wid) && commands[wid]->busy();
            entry["waiting"] = false;
            entry["count"] = 0;
            entry["target"] = session.value("selected");
            workspaceList.append(entry);
        }
        auto &item = workspaceList[positions.value(wid)];
        auto entry = item.toMap();
        entry["busy"] = entry.value("busy").toBool() || session.value("busy").toBool();
        entry["count"] = entry.value("count").toInt() + 1;
        if (session.value("waiting").toBool()) {
            entry["waiting"] = true;
            entry["target"] = session.value("id");
        }
        item = entry;
    }
    std::sort(tabList.begin(), tabList.end(), [](const auto &a, const auto &b) {
        return a.toMap().value("id").toLongLong() < b.toMap().value("id").toLongLong();
    });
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

void Workbench::publishNotice(const UiText &text) {
    lastNotice = text;
    emit noticeTextChanged();
    emit notice(noticeText());
}

void Workbench::retranslate() {
    if (lastNotice.source)
        emit noticeTextChanged();
    repo.retranslate();
    conversations.retranslate();
    refresh(active);
}

void Workbench::select(qint64 session, qint64 match, int offset) {
    if (!session)
        return;
    if (!persistDraft())
        return;
    auto snapshot = store.session(session);
    if (snapshot.isEmpty())
        return;
    if (!store.select(session))
        return;
    active = session;
    const auto previous = workspace;
    workspace = snapshot.value("workspace").toLongLong();
    record = std::move(snapshot);
    record["selected"] = session;
    record["archived"] = record["closed"] = false;
    draft = record.value("draft").toString();
    if (!commands.contains(workspace)) {
        auto *job = new Command(directory(), this);
        commands[workspace] = job;
        connect(job, &Command::changed, this, &Workbench::refreshNavigation);
        connect(job, &Command::finished, this, [this, path = directory()] {
            if (!path.isEmpty() && directory() == path)
                repo.refresh();
        });
    }
    if (previous != workspace) {
        if (repo.directory() != directory())
            repo.open(directory());
        else {
            repo.inspect({}, {});
            if (!directory().isEmpty())
                repo.refresh();
        }
    }
    emit currentChanged();
    refreshNavigation();
    sessionDiff.set(session, store.patch(session));
    conversations.select(session, match, offset);
    emit selected();
}

void Workbench::newWorkspace(qint64 project, const QString &agent, const QString &title, bool reuseDirectory) {
    if (!Profiles::supports(agent))
        return;
    const auto folder = reuseDirectory && project == record.value("project").toLongLong()
        ? record.value("directory").toString() : QString();
    select(store.createWorkspace(project, agent, title.simplified().left(96), folder));
}

void Workbench::addTab(const QString &agent) {
    if (workspace && Profiles::supports(agent))
        select(store.addTab(workspace, agent));
}

void Workbench::closeTab(qint64 session) {
    if (conversations.busy(session)) {
        showNotice(QT_TR_NOOP("Finish the task or respond to the pending approval first."));
        return;
    }
    const auto replacement = store.closeTab(session);
    if (!replacement)
        showNotice(QT_TR_NOOP("Keep at least one agent tab open in each workspace."));
    else if (session == active)
        select(replacement);
    else
        refreshNavigation();
}

void Workbench::openProject(const QUrl &folder) {
    const QFileInfo info(folder.toLocalFile());
    if (!folder.isLocalFile() || !info.isDir() || !info.isReadable()) {
        showNotice(QT_TR_NOOP("Select an accessible local folder."));
        return;
    }
    const auto path = info.canonicalFilePath();
    if (pendingWorktrees.contains(path)) {
        retryWorktrees();
        if (pendingWorktrees.contains(path)) {
            reportPendingWorktree(path);
            return;
        }
    }
    select(store.openProject(path, info.fileName().isEmpty() ? path : info.fileName()));
}

void Workbench::worktreeCreated(const QString &path) {
    const auto tab = store.registerWorktree(worktreeProject, path);
    if (!tab) {
        pendingWorktrees.insert(path, worktreeProject);
        worktreeTimer.start();
        emit worktreeFinished(0);
        reportPendingWorktree(path);
        return;
    }
    refreshNavigation();
    emit worktreeFinished(tab);
    if (active != tab)
        showNotice(QT_TR_NOOP("Added worktree %1"), QDir::toNativeSeparators(path));
}

void Workbench::reportPendingWorktree(const QString &path) {
    showNotice(QT_TR_NOOP("Worktree created at %1. Relay is retrying the workspace save. Keep this window open until it finishes."),
               QDir::toNativeSeparators(path));
}

void Workbench::retryWorktrees() {
    // Git has already succeeded. Only retry SQLite, and never navigate
    // from a delayed registration into a new dialog or another tab.
    while (!pendingWorktrees.isEmpty()) {
        const auto path = pendingWorktrees.firstKey();
        if (!store.registerWorktree(pendingWorktrees.first(), path))
            return;
        pendingWorktrees.remove(path);
        refreshNavigation();
        showNotice(QT_TR_NOOP("Added worktree %1"), QDir::toNativeSeparators(path));
    }
    worktreeTimer.stop();
}

void Workbench::showFolder() {
    if (directory().isEmpty() || !QDir(directory()).exists() ||
        !QDesktopServices::openUrl(QUrl::fromLocalFile(directory())))
        showNotice(QT_TR_NOOP("Could not open the project folder."));
}

void Workbench::rename(const QString &title) {
    if (title.simplified().isEmpty())
        return;
    store.rename(workspace, title.simplified().left(96));
    refresh(active);
}

void Workbench::pin(bool pinned) {
    store.pin(workspace, pinned);
    refresh(active);
}

void Workbench::markDone(bool done) {
    store.setStatus(workspace, done ? "done" : "open");
    refresh(active);
}

void Workbench::archive() {
    for (const auto &tab : tabList) {
        const auto data = tab.toMap();
        if (data.value("busy").toBool() || data.value("waiting").toBool() || command()->busy()) {
            showNotice(QT_TR_NOOP("This workspace still has running tasks or pending approvals."));
            return;
        }
    }
    if (!persistDraft() || !store.archive(workspace, true))
        return;
    const auto old = workspace;
    qint64 next = 0;
    for (const auto &item : std::as_const(workspaceList)) {
        const auto row = item.toMap();
        if (row.value("workspace") != record.value("workspace")) {
            next = row.value("selected").toLongLong();
            break;
        }
    }
    if (!next)
        next = store.createWorkspace(record.value("project").toLongLong(), "Codex");
    select(next);
    if (old != workspace)
        commands.take(old)->deleteLater();
    showNotice(QT_TR_NOOP("Workspace archived. Reopen it from History."));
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
    if (directory().isEmpty() || !QDir(directory()).exists()) {
        showNotice(QT_TR_NOOP("The project folder is missing. Check the path or add the project again."));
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
