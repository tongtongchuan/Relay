#pragma once

#include "core/uitext.h"
#include <QObject>
#include <QVariant>
#include <memory>

// One selected project, one serialized queue. Paths in snapshots and inspector
// requests are always relative to directory(), even inside a Git subdirectory.
class Repository final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString directory READ directory NOTIFY updated)
    Q_PROPERTY(bool isGit READ isGit NOTIFY updated)
    Q_PROPERTY(QString branch READ branch NOTIFY updated)
    Q_PROPERTY(quint64 commitRevision READ commitRevision NOTIFY updated)
    Q_PROPERTY(QStringList branches READ branches NOTIFY updated)
    Q_PROPERTY(QStringList files READ files NOTIFY updated)
    Q_PROPERTY(QVariantList changes READ changes NOTIFY updated)
    Q_PROPERTY(QVariantList commits READ commits NOTIFY updated)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QVariantMap preview READ preview NOTIFY previewChanged)

public:
    explicit Repository(QObject *parent = nullptr);
    ~Repository() override;

    QString directory() const;
    bool isGit() const;
    QString branch() const;
    quint64 commitRevision() const;
    QStringList branches() const;
    QStringList files() const;
    QVariantList changes() const;
    QVariantList commits() const;
    QString error() const;
    bool busy() const;
    Q_INVOKABLE bool writing() const;
    QVariantMap preview() const;

    // Empty directory detaches. No read from the previous project is published.
    void open(const QString &directory);
    void retranslate();
    Q_INVOKABLE void refresh();
    // mode: file, diff, staged, unstaged or commit (path = full hash).
    Q_INVOKABLE void inspect(const QString &path, const QString &mode);

    // Writes require an idle, loaded repository. Failures emit notice().
    Q_INVOKABLE void setStaged(const QString &path, bool staged);
    Q_INVOKABLE void commit(const QString &message, quint64 reviewedRevision);
    void commit(const QString &message) { commit(message, commitRevision()); }
    Q_INVOKABLE void createWorktree(const QString &branch);

signals:
    void updated();
    void errorChanged();
    void previewChanged();
    void busyChanged();
    void notice(const UiText &message);
    void committed();
    // A project switch never cancels a write. Report the originating selection
    // so the receiver can register a new worktree without changing focus.
    void worktreeStarted();
    void worktreeCreated(const QString &directory, const QString &sourceDirectory);

private:
    void showNotice(const char *source) { emit notice({"Repository", source, {}}); }
    struct State;
    std::unique_ptr<State> state;
};
