#pragma once
#include "core/command.h"
#include "core/conversations.h"
#include "core/profiles.h"
#include "core/uitext.h"
#include "models/filetree.h"
#include "core/git/repository.h"
#include "sessiondiff.h"
#include <QUrl>

class Workbench final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList projects READ projects NOTIFY navigationChanged)
    Q_PROPERTY(QVariantList workspaces READ workspaces NOTIFY navigationChanged)
    Q_PROPERTY(QVariantList tabs READ tabs NOTIFY navigationChanged)
    Q_PROPERTY(QVariantMap current READ current NOTIFY currentChanged)
    Q_PROPERTY(QVariantList changes READ changes NOTIFY changesChanged)
    Q_PROPERTY(bool parsing READ parsing NOTIFY changesChanged)
    Q_PROPERTY(bool changesLimited READ changesLimited NOTIFY changesChanged)
    Q_PROPERTY(bool anyRunning READ anyRunning NOTIFY navigationChanged)
    Q_PROPERTY(QString noticeText READ noticeText NOTIFY noticeTextChanged)
    Q_PROPERTY(Messages *messages READ messages CONSTANT)
    Q_PROPERTY(Profiles *profiles READ profiles CONSTANT)
    Q_PROPERTY(FileTree *fileTree READ fileTree CONSTANT)
    Q_PROPERTY(Repository *repository READ repository CONSTANT)
    Q_PROPERTY(Command *command READ command NOTIFY currentChanged)

public:
    explicit Workbench(const QString &database, QObject *parent = nullptr);
    ~Workbench() override;
    QVariantList projects() const { return projectList; }
    QVariantList workspaces() const { return workspaceList; }
    QVariantList tabs() const { return tabList; }
    QVariantMap current() const;
    QVariantList changes() const { return sessionDiff.changes(); }
    bool parsing() const { return sessionDiff.busy(); }
    bool changesLimited() const { return sessionDiff.limited(); }
    Q_INVOKABLE QVariantMap sessionPreview(const QString &path) const { return sessionDiff.inspect(path); }
    bool anyRunning() const;
    QString noticeText() const { return lastNotice.message(); }
    Messages *messages() { return conversations.messages(); }
    Profiles *profiles() { return &agents; }
    FileTree *fileTree() { return &tree; }
    Repository *repository() { return &repo; }
    Command *command() { return commands.value(workspace); }

    Q_INVOKABLE void searchHistory(const QString &term) { store.search(term.trimmed()); }
    Q_INVOKABLE void select(qint64 session, qint64 match = 0, int offset = 0);
    Q_INVOKABLE void newWorkspace(qint64 project, const QString &agent = "Codex",
                                  const QString &title = {}, bool reuseDirectory = false);
    Q_INVOKABLE void addTab(const QString &agent);
    Q_INVOKABLE void closeTab(qint64 session);
    Q_INVOKABLE void openProject(const QUrl &folder);
    Q_INVOKABLE void showFolder();
    Q_INVOKABLE QString localPath(const QUrl &file) const { return file.toLocalFile(); }
    Q_INVOKABLE void rename(const QString &title);
    Q_INVOKABLE void pin(bool pinned);
    Q_INVOKABLE void markDone(bool done);
    Q_INVOKABLE void archive();
    Q_INVOKABLE void saveDraft(const QString &text);
    Q_INVOKABLE void configure(const QString &model, bool writable, const QString &effort = {});
    Q_INVOKABLE bool send(const QString &text);
    Q_INVOKABLE void stop() { conversations.stop(); }
    Q_INVOKABLE void stopAll();
    Q_INVOKABLE bool prepareClose();
    void decide(bool accepted) { conversations.decide(accepted); }
    Q_INVOKABLE void decide(bool accepted, qint64 session, quint64 revision) {
        if (session == active && revision == conversations.approvalRevision(active))
            conversations.decide(accepted);
    }
    Q_INVOKABLE void copy(const QString &text);
    Q_INVOKABLE QString highlight(const QString &line, const QString &path = {}) const;
    Q_INVOKABLE QString markdown(const QString &text) const;
    void retranslate();

signals:
    void currentChanged();
    void historyReady(const QVariantList &rows);
    void navigationChanged();
    void changesChanged();
    void selected();
    // Zero means Git succeeded but registering the workspace is pending.
    void worktreeFinished(qint64 session);
    void notice(const QString &text);
    void noticeTextChanged();

private:
    void publishNotice(const UiText &text);
    void showNotice(const char *source, const QString &detail = {}) {
        publishNotice({"Workbench", source, detail});
    }
    void refresh(qint64 session);
    void refreshNavigation();
    bool persistDraft();
    void worktreeCreated(const QString &directory);
    void retryWorktrees();
    void reportPendingWorktree(const QString &path);
    QString relativeTime(qint64 stamp) const;
    QVariantMap describe(QVariantMap row) const;
    QString directory() const;
    Store store;
    Conversations conversations;
    Profiles agents;
    Repository repo;
    FileTree tree;
    UiText lastNotice;
    QHash<qint64, Command *> commands;
    qint64 worktreeProject = 0;
    QMap<QString, qint64> pendingWorktrees; // Created directory -> submitting project ID.
    QTimer worktreeTimer;
    QTimer draftTimer;
    QTimer dateTimer;
    qint64 active = 0;
    qint64 workspace = 0;
    QString draft;
    bool draftDirty = false;
    QVariantMap record;
    QVariantList projectList;
    QVariantList workspaceList;
    QVariantList tabList;
    SessionDiff sessionDiff;
};
