#pragma once
#include "core/conversations.h"
#include "core/profiles.h"
#include "core/uitext.h"
#include "models/filetree.h"
#include "sessiondiff.h"
#include "workspacefiles.h"
#include <QUrl>

class Workbench final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList workspaces READ workspaces NOTIFY navigationChanged)
    Q_PROPERTY(QVariantList currentSessions READ currentSessions NOTIFY navigationChanged)
    Q_PROPERTY(QVariantMap current READ current NOTIFY currentChanged)
    Q_PROPERTY(QVariantList changes READ changes NOTIFY changesChanged)
    Q_PROPERTY(bool parsing READ parsing NOTIFY changesChanged)
    Q_PROPERTY(bool changesLimited READ changesLimited NOTIFY changesChanged)
    Q_PROPERTY(bool anyRunning READ anyRunning NOTIFY navigationChanged)
    Q_PROPERTY(QString noticeText READ noticeText NOTIFY noticeTextChanged)
    Q_PROPERTY(Messages *messages READ messages CONSTANT)
    Q_PROPERTY(Profiles *profiles READ profiles CONSTANT)
    Q_PROPERTY(FileTree *fileTree READ fileTree CONSTANT)
    Q_PROPERTY(WorkspaceFiles *workspaceFiles READ workspaceFiles CONSTANT)

public:
    explicit Workbench(const QString &database, QObject *parent = nullptr);
    ~Workbench() override;
    QVariantList workspaces() const { return workspaceList; }
    QVariantList currentSessions() const { return sessionList; }
    QVariantMap current() const;
    QVariantList changes() const { return sessionDiff.changes(); }
    bool parsing() const { return sessionDiff.busy(); }
    bool changesLimited() const { return sessionDiff.limited(); }
    Q_INVOKABLE QVariantMap sessionPreview(const QString &path) const { return sessionDiff.inspect(path); }
    bool anyRunning() const { return conversations.anyRunning(); }
    QString noticeText() const { return lastNotice.message(); }
    Messages *messages() { return conversations.messages(); }
    Profiles *profiles() { return &agents; }
    FileTree *fileTree() { return &tree; }
    WorkspaceFiles *workspaceFiles() { return &files; }

    Q_INVOKABLE void searchHistory(const QString &term) { store.search(term.trimmed()); }
    Q_INVOKABLE void select(qint64 session, qint64 match = 0, int offset = 0);
    Q_INVOKABLE void newSession(qint64 workspace, const QString &agent);
    Q_INVOKABLE void openWorkspace(const QUrl &folder);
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
    Q_INVOKABLE void stopAll() { conversations.stopAll(); }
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
    void notice(const QString &text);
    void noticeTextChanged();

private:
    void showNotice(const char *source, const QString &detail = {});
    void refresh(qint64 session);
    void refreshNavigation();
    void activate(QVariantMap snapshot, qint64 match = 0, int offset = 0);
    bool persistDraft();
    QString relativeTime(qint64 stamp) const;
    QVariantMap describe(QVariantMap row) const;
    QString directory() const;
    Store store;
    Conversations conversations;
    Profiles agents;
    WorkspaceFiles files;
    FileTree tree;
    UiText lastNotice;
    QTimer draftTimer;
    QTimer dateTimer;
    qint64 active = 0;
    qint64 workspace = 0;
    QString draft;
    bool draftDirty = false;
    QVariantMap record;
    QVariantList workspaceList;
    QVariantList sessionList;
    SessionDiff sessionDiff;
};
