#include "workbenchwindow.h"

#include <QDir>
#include <QFile>
#include <QProcess>
#include <QQuickItem>
#include <QQuickWindow>
#include <QScopeGuard>
#include <QSemaphore>
#include <QThreadPool>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTest>

namespace {
const QString path = "src/搜索/联想 搜索.ts";
const QByteArray original = R"(export const delay = 100

export function suggest(query: string) {
  return fetch('/api/search?q=' + query)
}
)";
const QByteArray edited = R"(export const delay = 300

export function suggest(query: string, signal: AbortSignal) {
  const q = encodeURIComponent(query.trim())
  return fetch('/api/search?q=' + q, { signal })
}
)";

QByteArray git(const QString &directory, const QStringList &args, const QByteArray &input = {}) {
    QProcess process;
    process.setWorkingDirectory(directory);
    process.start("git", args);
    if (!input.isEmpty())
        process.write(input);
    process.closeWriteChannel();
    if (!process.waitForFinished(10000) || process.exitStatus() != QProcess::NormalExit || process.exitCode()) {
        const auto message = args.join(' ') + " " + QString::fromUtf8(process.readAllStandardError());
        QTest::qFail(qPrintable(message), __FILE__, __LINE__);
    }
    return process.readAllStandardOutput();
}

bool save(const QString &fileName, const QByteArray &content) {
    QFile file(fileName);
    return file.open(QIODevice::WriteOnly) && file.write(content) == content.size();
}

bool seed(const QString &directory) {
    git(directory, {"init", "--initial-branch=main"});
    git(directory, {"config", "core.autocrlf", "false"});
    // Import a disposable history without invoking a signer or a user's hooks.
    auto file = [](const QByteArray &name, const QByteArray &bytes) {
        return "M 100644 inline " + name + "\ndata " + QByteArray::number(bytes.size()) + '\n' + bytes + '\n';
    };
    git(directory, {"fast-import", "--quiet"},
        "commit refs/heads/main\ncommitter Relay Tests <tests@example.test> 1700000000 +0000\n"
        "data 16\nAdd search panel\n"
        + file("README.md", "# Atlas\n\nLocal storefront\n")
        + file("src/index.ts", "export const version = 1\n")
        + file(path.toUtf8(), original) + "done\n");
    git(directory, {"checkout", "HEAD", "--", "."});
    return save(directory + '/' + path, edited)
        && save(directory + "/src/index.ts", "export const version = 2\n")
        && save(directory + "/搜索说明.md", "# Suggestions\n");
}

QQuickItem *visibleItem(QQuickItem *root, const QString &name) {
    if (!root->isVisible())
        return nullptr;
    if (root->objectName() == name)
        return root;
    for (auto *child : root->childItems()) {
        if (auto *found = visibleItem(child, name))
            return found;
    }
    return nullptr;
}

struct Window : WorkbenchWindow {
    Window(Workbench &desk, Language &language) : view(open(desk, language, {1400, 900})) {}
    QQuickWindow *view;

    QQuickItem *item(const QString &name) const { return visibleItem(view->contentItem(), name); }

    bool click(const QString &name) const {
        // Give the layouts and recycled ListView delegates a chance to settle.
        QCoreApplication::processEvents();
        view->grabWindow();
        auto *button = item(name);
        if (!button || !button->isEnabled())
            return false;
        const auto center = button->mapToScene({button->width() / 2, button->height() / 2}).toPoint();
        if (!QRect(QPoint(), view->size()).contains(center))
            return false;
        QTest::mouseClick(view, Qt::LeftButton, Qt::NoModifier, center);
        QCoreApplication::processEvents();
        return true;
    }

    bool type(const QString &field, const QByteArray &value) const {
        if (!click(field) || !item(field) || !item(field)->hasActiveFocus())
            return false;
        for (const char key : value)
            QTest::keyClick(view, key);
        return item(field)->property("text").toByteArray() == value;
    }

    bool capture(const QString &label) const {
        if (!qEnvironmentVariableIsSet("RELAY_CAPTURE"))
            return true;
        QCoreApplication::processEvents();
        return view->grabWindow().save(QString("repository-%1-%2.png").arg(QTest::currentDataTag(), label));
    }
};
} // namespace

class RepositoryUiTests : public QObject {
    Q_OBJECT
private slots:
    void translateCachedErrors() {
        QTemporaryDir project;
        QVERIFY(project.isValid());
        Language language(false, "en");
        Workbench desk(":memory:");
        Window ui(desk, language);
        QVERIFY(ui.view);
        auto *repo = desk.repository();
        {
            const auto oldPath = qgetenv("PATH");
            const auto restore = qScopeGuard([&] { qputenv("PATH", oldPath); });
            qputenv("PATH", QFile::encodeName(project.path()));
            desk.openWorkspace(QUrl::fromLocalFile(project.path()));
            QTRY_VERIFY(!repo->busy());
        }
        QTRY_VERIFY(ui.item("repositoryError"));
        auto *error = ui.item("repositoryError");
        QCOMPARE(error->property("text").toString(), "Git not found. Check PATH.");
        repo->inspect("../outside", "file");
        QTRY_VERIFY(!repo->busy());
        QCOMPARE(repo->preview()["error"].toString(), "Cannot preview this path or commit.");
        QSignalSpy operations(repo, &Repository::busyChanged);
        QSignalSpy scans(repo, &Repository::updated);
        QSignalSpy previews(repo, &Repository::previewChanged);
        language.setChoice("zh_CN");
        QCOMPARE(error->property("text").toString(), "未找到 Git，请检查 PATH。");
        QCOMPARE(repo->preview()["error"].toString(), "无法预览此路径或提交。");
        language.setChoice("en");
        QCOMPARE(error->property("text").toString(), "Git not found. Check PATH.");
        QCOMPARE(previews.size(), 2);
        QCOMPARE(scans.size(), 0);
        QCOMPARE(operations.size(), 0);
    }

    void translateActiveNotice() {
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto project = workspace.filePath("project");
        QVERIFY(QDir().mkpath(project));
        QVERIFY(seed(project));
        Language language(false, "en");
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(project));
        auto *repo = desk.repository();
        Window ui(desk, language);
        QVERIFY(ui.view);
        QTRY_VERIFY(!repo->busy());
        QSignalSpy notices(&desk, &Workbench::notice);
        QVERIFY(ui.click("worktree"));
        QTRY_VERIFY(ui.item("branchName"));
        QVERIFY(ui.type("branchName", "bad name"));
        QVERIFY(ui.click("performGit"));
        QTRY_COMPARE(notices.size(), 1);
        QTest::keyClick(ui.view, Qt::Key_Escape);
        QTRY_VERIFY(!ui.item("branchName"));
        auto *toast = ui.item("toastLabel");
        QVERIFY(toast);
        QCOMPARE(toast->property("text").toString(), "Invalid Git branch name.");
        language.setChoice("zh_CN");
        QCOMPARE(repo->error(), "无效的 Git 分支名称。");
        QCOMPARE(toast->property("text").toString(), repo->error());
        repo->refresh();
        QTRY_VERIFY(!repo->busy());
        QVERIFY(repo->error().isEmpty());
        language.setChoice("en");
        QCOMPARE(toast->property("text").toString(), "Invalid Git branch name.");
        QCOMPARE(notices.size(), 1);

        // Git itself rejects a second worktree for the checked-out branch.
        language.setChoice("zh_CN");
        repo->createWorktree("main");
        QCOMPARE(repo->worktreeTarget(), repo->directory() + "-main");
        QTRY_COMPARE(notices.size(), 2);
        QVERIFY(repo->worktreeTarget().isEmpty());
        const auto original = repo->error();
        QVERIFY(!original.isEmpty());
        QCOMPARE(toast->property("text").toString(), original);
        language.setChoice("en");
        QCOMPARE(toast->property("text").toString(), original);
        QCOMPARE(notices.size(), 2);

        desk.openWorkspace({});
        QCOMPARE(toast->property("text").toString(), "Select an accessible local folder.");
        language.setChoice("zh_CN");
        QCOMPARE(toast->property("text").toString(), "请选择一个可用的本地文件夹。");
        QCOMPARE(notices.size(), 3);
    }

    void reusedWorktreePath_data() {
        QTest::addColumn<bool>("archived");
        QTest::newRow("archived session") << true;
        QTest::newRow("open session") << false;
    }

    void reusedWorktreePath() {
        QFETCH(bool, archived);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto atlas = workspace.filePath("atlas");
        const auto old = atlas + "-topic";
        QVERIFY(QDir().mkpath(old));
        QVERIFY(QDir().mkpath(atlas));
        QVERIFY(seed(atlas));
        Workbench desk(":memory:");
        auto *repo = desk.repository();
        desk.openWorkspace(QUrl::fromLocalFile(old));
        const auto obsolete = desk.current().value("id").toLongLong();
        const auto reused = desk.current().value("workspace");
        desk.configure("old model", true);
        desk.saveDraft("old draft");
        if (!archived)
            desk.newSession(reused.toLongLong(), "Pi");
        desk.openWorkspace(QUrl::fromLocalFile(atlas));
        const auto origin = desk.current().value("workspace");
        if (archived) {
            desk.select(obsolete);
            desk.archive();
        }
        QTRY_VERIFY(!repo->busy());
        QCOMPARE(desk.current().value("workspace"), origin);
        QVERIFY(QDir().rename(old, workspace.filePath("moved")));

        QSignalSpy finished(&desk, &Workbench::worktreeFinished);
        for (const auto &branch : {"topic", "inner"}) {
            const auto target = repo->directory() + '-' + branch;
            repo->createWorktree(branch);
            if (QString(branch) == "topic" && !archived) {
                // Let Git materialize the checkout without delivering its completion event.
                QVERIFY(QThreadPool::globalInstance()->waitForDone(10000));
                QVERIFY(QFileInfo::exists(target + "/.git"));
                QVERIFY(finished.isEmpty());
                desk.openWorkspace(QUrl::fromLocalFile(target));
                QCOMPARE(desk.current().value("workspace"), origin);
                desk.archive(); // Closing the source selects the existing Pi session.
                QCOMPARE(desk.current().value("agent").toString(), "Pi");
                desk.archive(); // Its existing sibling remains available.
                QCOMPARE(desk.current().value("id").toLongLong(), obsolete);
                desk.archive(); // A replacement session would be created at the pending path.
                QCOMPARE(desk.current().value("id").toLongLong(), obsolete);
                QCOMPARE(desk.current().value("draft").toString(), "old draft");
                QCOMPARE(repo->worktreeTarget(), target);
                desk.newSession(reused.toLongLong(), "Pi");
                QCOMPARE(desk.current().value("id").toLongLong(), obsolete);
                desk.profiles()->save("Codex", workspace.filePath("missing-codex"));
                QSignalSpy notices(&desk, &Workbench::notice);
                QVERIFY(!desk.send("old write permission"));
                QCOMPARE(notices.size(), 1);
                QVERIFY(notices.first().first().toString().contains(QDir::toNativeSeparators(target)));
            }
            // Switching away cannot redirect registration to the foreground folder.
            desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
            const auto foreground = desk.current().value("id");
            QTRY_VERIFY(!repo->busy());
            QVERIFY(repo->worktreeTarget().isEmpty());
            QCOMPARE(desk.current().value("id"), foreground);
            QCOMPARE(finished.size(), 1);
            const auto session = finished.takeFirst().first().toLongLong();
            QVERIFY(session && session != obsolete);
            desk.select(session);
            QTRY_VERIFY(!repo->busy());
            QCOMPARE(repo->branch(), branch);
            QCOMPARE(repo->directory(), target);
            QVERIFY(desk.current().value("workspace") != origin);
            if (QString(branch) == "topic")
                QCOMPARE(desk.current().value("workspace"), reused);
            QVERIFY(!desk.current().value("writable").toBool());
            QVERIFY(desk.current().value("model").toString().isEmpty());
            QCOMPARE(desk.currentSessions().size(), 1);
            desk.openWorkspace(QUrl::fromLocalFile(target));
            QCOMPARE(desk.current().value("id").toLongLong(), session);
            if (QString(branch) == "topic") {
                desk.archive();
                QVERIFY(desk.current().value("id").toLongLong() != obsolete);
                desk.openWorkspace(QUrl::fromLocalFile(target));
                QVERIFY(!desk.current().value("writable").toBool());
                QTRY_VERIFY(!repo->busy());
            }
        }
        desk.select(obsolete);
        QCOMPARE(desk.current().value("draft").toString(), "old draft");
    }

    void failedWorktree_data() {
        QTest::addColumn<bool>("existing");
        QTest::addColumn<bool>("background");
        QTest::addColumn<bool>("locked");
        QTest::newRow("rejected before checkout") << true << false << false;
        QTest::newRow("hook failed after checkout") << false << false << false;
        QTest::newRow("hook failed after switching away") << false << true << false;
        QTest::newRow("hook failed with a busy database") << false << false << true;
    }

    void failedWorktree() {
        QFETCH(bool, existing);
        QFETCH(bool, background);
        QFETCH(bool, locked);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto atlas = workspace.filePath("atlas");
        const auto target = atlas + "-topic";
        QVERIFY(QDir().mkpath(atlas));
        QVERIFY(seed(atlas));
        const auto hooks = atlas + "/.git/hooks";
        git(atlas, {"config", "core.hooksPath", hooks});
        if (existing)
            git(atlas, {"worktree", "add", "--detach", target, "HEAD"});
        else
            QVERIFY(QDir().mkpath(target));
        const auto hook = hooks + "/post-checkout";
        QVERIFY(QDir().mkpath(hooks));
        QVERIFY(save(hook, "#!/bin/sh\necho relay-hook-failed >&2\nexit 1\n"));
        QVERIFY(QFile::setPermissions(hook, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner));

        const auto database = workspace.filePath("relay.sqlite");
        Workbench desk(database);
        desk.openWorkspace(QUrl::fromLocalFile(target));
        const auto old = desk.current()["id"];
        desk.configure("old model", true);
        desk.openWorkspace(QUrl::fromLocalFile(atlas));
        auto *repo = desk.repository();
        QTRY_VERIFY(!repo->busy());
        if (!existing)
            QVERIFY(QDir().rename(target, workspace.filePath("moved")));
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("hook-lock"); });
        auto other = QSqlDatabase::addDatabase("QSQLITE", "hook-lock");
        if (locked) {
            other.setDatabaseName(database);
            QVERIFY(other.open());
            QVERIFY(QSqlQuery(other).exec("BEGIN IMMEDIATE"));
        }
        QSignalSpy finished(&desk, &Workbench::worktreeFinished);
        repo->createWorktree("topic");
        if (background)
            desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        const auto foreground = desk.current()["id"];
        QTRY_VERIFY(!repo->busy());
        QVERIFY(finished.isEmpty());
        QCOMPARE(desk.current()["id"], foreground);
        QVERIFY(repo->worktreeTarget().isEmpty());
        QVERIFY(QFileInfo::exists(target + "/src/index.ts"));
        if (existing) {
            QVERIFY(!repo->error().isEmpty());
            desk.openWorkspace(QUrl::fromLocalFile(target));
            QCOMPARE(desk.current()["id"], old);
            QVERIFY(desk.current()["writable"].toBool());
            return;
        }
        QVERIFY(desk.noticeText().contains("relay-hook-failed"));
        if (locked) {
            const auto location = QDir::toNativeSeparators(QFileInfo(target).canonicalFilePath());
            QVERIFY(desk.noticeText().contains(location));
            QVERIFY(desk.noticeText().contains("retrying"));
            Language language(false, "zh_CN");
            desk.retranslate();
            QVERIFY(desk.noticeText().contains("正在重试保存工作区"));
            QVERIFY(desk.noticeText().contains(location));
            QVERIFY(desk.noticeText().endsWith(repo->error()));
            language.setChoice("en");
            desk.retranslate();
            QVERIFY(!desk.prepareClose());
            QVERIFY(desk.noticeText().contains("relay-hook-failed"));
            QVERIFY(QSqlQuery(other).exec("ROLLBACK"));
            QTRY_VERIFY(desk.noticeText().contains("Added worktree"));
            QVERIFY(desk.prepareClose());
        }
        if (!background) {
            QVERIFY(repo->error().contains("relay-hook-failed"));
            desk.archive();
            QCOMPARE(desk.current()["path"].toString(), QFileInfo(target).canonicalFilePath());
        } else {
            desk.openWorkspace(QUrl::fromLocalFile(target));
        }
        QVERIFY(desk.current()["id"] != old);
        QVERIFY(!desk.current()["writable"].toBool());
    }

#ifdef Q_OS_UNIX
    void worktreeCollision_data() {
        QTest::addColumn<bool>("foreign");
        QTest::newRow("same branch in another repository") << true;
        QTest::newRow("another branch in the same repository") << false;
    }

    void worktreeCollision() {
        QFETCH(bool, foreign);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto atlas = workspace.filePath("atlas");
        const auto target = atlas + "-topic";
        const auto other = workspace.filePath("other");
        QVERIFY(QDir().mkpath(atlas));
        QVERIFY(QDir().mkpath(target));
        QVERIFY(seed(atlas));
        if (foreign) {
            QVERIFY(QDir().mkpath(other));
            QVERIFY(seed(other));
        }
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(target));
        const auto old = desk.current()["id"];
        desk.configure("previous", true);
        desk.openWorkspace(QUrl::fromLocalFile(atlas));
        auto *repo = desk.repository();
        QTRY_VERIFY(!repo->busy());
        QVERIFY(QDir().rename(target, workspace.filePath("moved")));

        // Another process claims the path between Relay's preflight and Git's add.
        const auto wrapper = workspace.filePath("git");
        const auto script = QString("#!/bin/sh\n"
                                    "export PATH=\"${PATH#*:}\"\n"
                                    "case \"$*\" in\n"
                                    "  *'worktree add'*) git -C %1 worktree add -b %2 ../atlas-topic HEAD || exit 1 ;;\n"
                                    "esac\n"
                                    "exec git \"$@\"\n")
                                .arg(foreign ? "../other" : ".", foreign ? "topic" : "other");
        QVERIFY(save(wrapper, script.toUtf8()));
        QVERIFY(QFile::setPermissions(wrapper, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner));
        const auto path = qgetenv("PATH");
        const auto restore = qScopeGuard([&] { qputenv("PATH", path); });
        qputenv("PATH", QFile::encodeName(workspace.path()) + ':' + path);
        QSignalSpy created(repo, &Repository::worktreeCreated);
        repo->createWorktree("topic");
        QTRY_VERIFY(!repo->busy());
        QVERIFY(!repo->error().isEmpty());
        QVERIFY(QFileInfo::exists(target + "/.git"));
        QVERIFY(created.isEmpty());
        desk.openWorkspace(QUrl::fromLocalFile(target));
        QCOMPARE(desk.current()["id"], old);
        QVERIFY(desk.current()["writable"].toBool());
    }

    void redirectedWorkspace_data() {
        QTest::addColumn<QString>("suffix");
        QTest::newRow("root") << QString();
        QTest::newRow("subfolder") << QString("/src");
    }

    void redirectedWorkspace() {
        QFETCH(QString, suffix);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto atlas = workspace.filePath("atlas");
        const auto target = atlas + "-topic";
        // An alias as long as the root can still point to a subfolder.
        const auto old = workspace.filePath("review-tree");
        QVERIFY(QDir().mkpath(atlas));
        QVERIFY(QDir().mkpath(old));
        QVERIFY(seed(atlas));
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(old));
        const auto savedPath = desk.current()["path"];
        const auto previous = desk.current()["id"].toLongLong();
        const auto folder = desk.current()["workspace"].toLongLong();
        desk.configure("old", true);
        desk.saveDraft("previous draft");
        desk.openWorkspace(QUrl::fromLocalFile(atlas));
        const auto source = desk.current()["id"].toLongLong();
        auto *repo = desk.repository();
        QTRY_VERIFY(!repo->busy());
        QVERIFY(QDir().rename(old, workspace.filePath("moved")));
        QVERIFY(QFile::link(target + suffix, old));
        QSignalSpy finished(&desk, &Workbench::worktreeFinished);
        repo->createWorktree("topic");
        QVERIFY(QThreadPool::globalInstance()->waitForDone(10000));
        QVERIFY(finished.isEmpty());
        QCOMPARE(QFileInfo(old).canonicalFilePath(), repo->worktreeTarget() + suffix);
        desk.newSession(folder, "Pi");
        QCOMPARE(desk.current()["id"].toLongLong(), source);
        desk.select(previous);
        desk.profiles()->save("Codex", workspace.filePath("missing-codex"));
        QVERIFY(!desk.send("old write permission"));
        QVERIFY(desk.noticeText().contains("Wait for Git"));
        desk.select(source);
        QTRY_VERIFY(!repo->busy());
        QCOMPARE(finished.size(), 1);
        desk.archive();
        QCOMPARE(desk.current()["id"].toLongLong(), finished.first().first().toLongLong());
        desk.archive();
        QVERIFY(desk.current()["id"].toLongLong() != previous);
        QVERIFY(!desk.current()["writable"].toBool());
        desk.select(previous);
        QCOMPARE(desk.current()["draft"].toString(), "previous draft");
        QCOMPARE(desk.current()["path"], savedPath);
    }
#endif

    void worktreeScope_data() {
        QTest::addColumn<QString>("oldBranch");
        QTest::addColumn<bool>("nested");
        QTest::addColumn<bool>("linkAlias");
        QTest::newRow("nested workspace") << QString("topic") << true << false;
        QTest::newRow("native case sensitivity") << QString("Topic") << false << false;
#ifdef Q_OS_UNIX
        QTest::newRow("equivalent root paths") << QString("Topic") << false << true;
        QTest::newRow("equivalent parent paths") << QString("Topic") << true << true;
#endif
    }

    void worktreeScope() {
        QFETCH(QString, oldBranch);
        QFETCH(bool, nested);
        QFETCH(bool, linkAlias);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto atlas = workspace.filePath("atlas");
        const auto target = atlas + "-topic";
        const auto formerRoot = atlas + '-' + oldBranch;
        const auto old = nested ? formerRoot + "/src" : formerRoot;
        const auto neighbor = target + "-copy";
        QVERIFY(QDir().mkpath(atlas));
        QVERIFY(QDir().mkpath(old));
        QVERIFY(QDir().mkpath(neighbor));
        QVERIFY(seed(atlas));
        const bool reused = QFileInfo::exists(target) || linkAlias;
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(neighbor));
        const auto neighborId = desk.current()["id"];
        desk.openWorkspace(QUrl::fromLocalFile(old));
        const auto previous = desk.current()["id"].toLongLong();
        const auto folder = desk.current()["workspace"].toLongLong();
        desk.configure("old model", true);
        desk.saveDraft("keep this draft");
        desk.openWorkspace(QUrl::fromLocalFile(atlas));
        const auto source = desk.current()["id"];
        auto *repo = desk.repository();
        QTRY_VERIFY(!repo->busy());
        if (reused)
            QVERIFY(QDir().rename(formerRoot, workspace.filePath("moved")));

        QSignalSpy finished(&desk, &Workbench::worktreeFinished);
        repo->createWorktree("topic");
        QVERIFY(QThreadPool::globalInstance()->waitForDone(10000));
        QVERIFY(QFileInfo::exists(target + "/src/index.ts"));
        QVERIFY(finished.isEmpty());
        // Also exercise directory identity on systems with case-sensitive temporary storage.
        if (linkAlias && !QFileInfo::exists(formerRoot))
            QVERIFY(QFile::link(target, formerRoot));
        if (reused) {
            desk.openWorkspace(QUrl::fromLocalFile(old));
            QCOMPARE(desk.current()["id"], source);
            desk.newSession(folder, "Pi");
            QCOMPARE(desk.current()["id"], source);
            desk.select(previous);
            desk.profiles()->save("Codex", workspace.filePath("missing-codex"));
            QSignalSpy notices(&desk, &Workbench::notice);
            QVERIFY(!desk.send("old write permission"));
            QCOMPARE(notices.size(), 1);
            QVERIFY(notices.first().first().toString().contains(QDir::toNativeSeparators(repo->worktreeTarget())));
            desk.select(source.toLongLong());
        }
        QTRY_VERIFY(!repo->busy());
        QCOMPARE(finished.size(), 1);
        const auto fresh = finished.first().first().toLongLong();
        QVERIFY(fresh && fresh != previous);
        desk.openWorkspace(QUrl::fromLocalFile(neighbor));
        QCOMPARE(desk.current()["id"], neighborId);
        if (!reused) {
            desk.openWorkspace(QUrl::fromLocalFile(old));
            QCOMPARE(desk.current()["id"].toLongLong(), previous);
            QVERIFY(desk.current()["writable"].toBool());
            return;
        }
        // Exhaust every valid fallback. The only remaining choice must be a
        // replacement at the worktree root, never the old writable session.
        desk.archive();
        desk.select(source.toLongLong());
        desk.archive();
        QCOMPARE(desk.current()["id"].toLongLong(), fresh);
        desk.archive();
        const auto replacement = desk.current()["id"];
        QVERIFY(replacement.toLongLong() != previous);
        QCOMPARE(desk.current()["path"].toString(), QFileInfo(target).canonicalFilePath());
        QVERIFY(!desk.current()["writable"].toBool());
        desk.openWorkspace(QUrl::fromLocalFile(old));
        QVERIFY(desk.current()["id"].toLongLong() != previous);
        QVERIFY(!desk.current()["writable"].toBool());
        QCOMPARE(desk.current()["workspace"].toLongLong(), folder);
        QCOMPARE(desk.current()["id"] == replacement, !nested);
        QSignalSpy history(&desk, &Workbench::historyReady);
        desk.searchHistory("");
        const auto rows = history.first().first().toList();
        bool archived = false;
        for (const auto &entry : rows) {
            const auto row = entry.toMap();
            if (row.value("id").toLongLong() == previous)
                archived = row.value("archived").toBool();
        }
        QVERIFY(archived);
        desk.select(previous);
        QCOMPARE(desk.current()["draft"].toString(), "keep this draft");
    }

    void delayedWorktree_data() {
        QTest::addColumn<bool>("locked");
        QTest::newRow("dismissed form") << false;
        QTest::newRow("busy database") << true;
    }

    void delayedWorktree() {
        QFETCH(bool, locked);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto project = workspace.filePath("project");
        QVERIFY(QDir().mkpath(project));
        QVERIFY(seed(project));
        Language language(false, "en");
        Workbench desk(workspace.filePath("relay.sqlite"));
        auto *repo = desk.repository();
        Window ui(desk, language);
        QVERIFY(ui.view);
        const auto alias = project + "-Slow";
        QVERIFY(QDir().mkpath(alias + "/src"));
        desk.openWorkspace(QUrl::fromLocalFile(alias + "/src"));
        const auto previous = desk.current()["workspace"].toLongLong();
        desk.openWorkspace(QUrl::fromLocalFile(project));
        desk.newSession(desk.current()["workspace"].toLongLong(), "ACP");
        const auto source = desk.current().value("id");
        QTRY_VERIFY(!repo->busy());
        QVERIFY(QDir().rename(alias, workspace.filePath("moved")));
        QVERIFY(ui.click("worktree"));
        QTRY_VERIFY(ui.item("branchName"));
        QVERIFY(ui.type("branchName", "slow"));
        auto *pool = QThreadPool::globalInstance();
        const int threads = pool->maxThreadCount();
        QSemaphore started, unblock;
        const auto restore = qScopeGuard([&] {
            unblock.release();
            pool->waitForDone();
            pool->setMaxThreadCount(threads);
        });
        pool->setMaxThreadCount(1);
        pool->start([&] { started.release(); unblock.acquire(); });
        QVERIFY(started.tryAcquire(1, 5000));
        QSignalSpy created(repo, &Repository::worktreeCreated);
        QVERIFY(ui.click("performGit"));
        QTRY_VERIFY(repo->writing());
        // Neither spelling exists yet, so the volume cannot resolve the alias.
        desk.newSession(previous, "Pi");
        QCOMPARE(desk.current()["id"], source);
        if (locked) {
            const auto parent = desk.current().value("workspace");
            const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("tree-lock"); });
            auto other = QSqlDatabase::addDatabase("QSQLITE", "tree-lock");
            other.setDatabaseName(workspace.filePath("relay.sqlite"));
            QVERIFY(other.open());
            QSqlQuery lock(other);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            QSignalSpy notices(&desk, &Workbench::notice);
            unblock.release();
            QTRY_COMPARE(created.size(), 1);
            QTRY_VERIFY(!repo->busy());
            const auto sibling = created.first().first().toString();
            QVERIFY(QDir(sibling).exists());
            QVERIFY(!ui.item("branchName"));
            QVERIFY(!notices.isEmpty());
            QVERIFY(notices.last().first().toString().contains(QDir::toNativeSeparators(sibling)));
            QVERIFY(!ui.view->close());
            QVERIFY(lock.exec("ROLLBACK"));
            desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
            const auto selected = desk.current().value("id");
            QVERIFY(selected != source);
            const auto registered = [&] {
                int count = 0;
                for (const auto &row : desk.workspaces()) {
                    const auto entry = row.toMap();
                    if (entry.value("path") == sibling && entry.value("id") != parent)
                        ++count;
                }
                return count;
            };
            QTRY_COMPARE(registered(), 1);
            QCOMPARE(created.size(), 1);
            QCOMPARE(desk.current().value("id"), selected);
            QCOMPARE(ui.warnings.size(), 0);
            return;
        }
        QTest::keyClick(ui.view, Qt::Key_Escape);
        QTRY_VERIFY(!ui.item("branchName"));
        QVERIFY(ui.click("permission"));
        QTRY_VERIFY(ui.item("option_write"));
        QVERIFY(ui.click("option_write"));
        QTRY_VERIFY(ui.item("confirm"));
        unblock.release();
        QTRY_COMPARE(created.size(), 1);
        QTRY_VERIFY(!repo->busy());
        QCOMPARE(desk.current().value("id"), source);
        QVERIFY(ui.click("confirm"));
        QVERIFY(desk.current().value("writable").toBool());
        const auto sibling = created.first().first().toString();
        desk.openWorkspace(QUrl::fromLocalFile(sibling));
        QTRY_VERIFY(!repo->busy());
        QCOMPARE(desk.current().value("agent").toString(), "Codex");
        QVERIFY(!desk.current().value("writable").toBool());
        QCOMPARE(ui.warnings.size(), 0);
    }

    void stagedDeletionBadge() {
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir project;
        QVERIFY(project.isValid());
        QVERIFY(seed(project.path()));
        git(project.path(), {"rm", "--cached", "--", "README.md"});
        Language language(false, "en");
        Workbench desk(":memory:");
        auto *repo = desk.repository();
        Window ui(desk, language);
        QVERIFY(ui.view);
        desk.openWorkspace(QUrl::fromLocalFile(project.path()));
        QTRY_VERIFY(!repo->busy());
        QVERIFY(ui.click("commit"));
        QTRY_VERIFY(ui.item("commitStatus_README.md"));
        QCOMPARE(ui.item("commitStatus_README.md")->property("text").toString(), "D");
        QTest::keyClick(ui.view, Qt::Key_Escape);
        QTRY_VERIFY(!ui.item("commitMessage"));
        QVERIFY(ui.click("changeFilter"));
        QTRY_VERIFY(ui.item("option_staged"));
        QVERIFY(ui.click("option_staged"));
        QTRY_VERIFY(ui.item("file_README.md") && !ui.item("file_src/index.ts"));
        QCOMPARE(ui.item("file_README.md")->property("status").toString(), "D");
        QVERIFY(ui.click("changeFilter"));
        QTRY_VERIFY(ui.item("option_unstaged"));
        QVERIFY(ui.click("option_unstaged"));
        QTRY_VERIFY(ui.item("file_README.md") && ui.item("file_src/index.ts"));
        QCOMPARE(ui.item("file_README.md")->property("status").toString(), "?");

        // The new filter excludes this path entirely, so close its old patch.
        QVERIFY(ui.click("file_src/index.ts"));
        QTRY_VERIFY(!repo->busy() && ui.item("inspectorLines"));
        QVERIFY(ui.click("changeFilter"));
        QTRY_VERIFY(ui.item("option_staged"));
        QVERIFY(ui.click("option_staged"));
        QTRY_VERIFY(!ui.item("file_src/index.ts"));
        QCOMPARE(ui.view->property("page").toString(), "chat");
        QVERIFY(repo->preview().isEmpty());
        QVERIFY(ui.click("filesTab"));
        QTRY_VERIFY(ui.item("file_README.md") && !ui.item("file_README.md")->property("changes").toBool());
        QCOMPARE(ui.item("file_README.md")->property("status").toString(), "?");
        QVERIFY(ui.click("file_README.md"));
        QTRY_VERIFY(!repo->busy() && repo->preview()["text"].toString().startsWith("# Atlas"));
    }

    void workflow_data() {
        QTest::addColumn<QString>("locale");
        QTest::newRow("zh_CN") << QString("zh_CN");
        QTest::newRow("en") << QString("en");
    }

    void workflow() {
        QFETCH(QString, locale);
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git is not installed");
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto folder = workspace.filePath("Atlas 商城");
        QVERIFY(QDir().mkpath(folder));
        const auto project = QFileInfo(folder).canonicalFilePath();
        QVERIFY(seed(project));
        const auto status = git(project, {"status", "--porcelain", "-z"});
        const auto head = git(project, {"rev-parse", "HEAD"}).trimmed();

        Language language(false, locale);
        Workbench desk(workspace.filePath("relay.sqlite"));
        auto *repo = desk.repository();
        Window ui(desk, language);
        QVERIFY(ui.view);

        // Use the actual picker and its accepted handler. Its folder list is
        // platform-dependent, so set the selection through the dialog property.
        auto *picker = ui.view->findChild<QObject *>("folderPicker");
        QVERIFY(picker);
        QVERIFY(picker->setProperty("currentFolder", QUrl::fromLocalFile(workspace.path())));
        QVERIFY(ui.click("openFolder"));
        QTRY_VERIFY(picker->property("visible").toBool());
        QVERIFY(picker->setProperty("selectedFolder", QUrl::fromLocalFile(project)));
        QVERIFY(QMetaObject::invokeMethod(picker, "accept"));
        QTRY_VERIFY(!picker->property("visible").toBool());
        // Offscreen Qt can leave keyboard focus in the hidden popup window.
        ui.view->requestActivate();
        QTRY_VERIFY(QGuiApplication::focusWindow() == ui.view);
        QTRY_COMPARE(repo->directory(), project);
        QTRY_VERIFY(!repo->busy());
        QVERIFY2(repo->isGit(), qPrintable(repo->error()));
        QCOMPARE(repo->branch(), "main");
        QCOMPARE(repo->changes().size(), 3);
        QCOMPARE(desk.current()["path"].toString(), project);
        const auto originalWorkspace = desk.current()["workspace"].toString();
        const auto originalSession = desk.current()["id"].toString();
        const auto review = locale == "zh_CN" ? QString("检查搜索联想") : QString("Review suggestions");
        desk.rename(review);
        desk.pin(true);
        QVERIFY(ui.click("newSession_" + originalWorkspace));
        QVERIFY(ui.click("option_Pi"));
        QTRY_COMPARE(desk.current()["agent"].toString(), "Pi");
        desk.rename(locale == "zh_CN" ? "更新使用说明" : "Update README");
        QCOMPARE(desk.current()["workspace"].toString(), originalWorkspace);
        QCOMPARE(desk.workspaces().size(), 1);
        QVERIFY(ui.click("session_" + originalSession));
        QCOMPARE(desk.current()["title"].toString(), review);
        QCOMPARE(repo->directory(), project);
        QCOMPARE(repo->changes().size(), 3);

        const auto row = "file_" + path;
        const auto stage = "stage_" + path;
        QTRY_VERIFY(ui.item("changesTab")->property("selected").toBool());
        QTRY_VERIFY(ui.item(stage) && ui.item(stage)->isEnabled());
        QVERIFY(ui.click("filesTab"));
        repo->refresh();
        QTRY_VERIFY(!repo->busy());
        QVERIFY(ui.item("filesTab")->property("selected").toBool());
        QVERIFY(ui.click("changesTab"));
        QTRY_VERIFY(ui.item(stage) && ui.item(stage)->isEnabled());
        QVERIFY(ui.click(row));
        QTRY_VERIFY(!repo->busy() && ui.item("inspectorLines"));
        QCOMPARE(ui.view->property("previewMode").toString(), "diff");
        QCOMPARE(ui.view->property("previewPath").toString(), path);
        QTRY_VERIFY(ui.item("codeRow1") && ui.item("codeRow2"));
        QCOMPARE(ui.item("codeRow1")->property("mark").toString(), "-");
        QCOMPARE(ui.item("codeRow2")->property("mark").toString(), "+");
        QCOMPARE(ui.item("codeRow2")->property("value").toString(), "export const delay = 300");
        QVERIFY(ui.capture("changes"));

        QVERIFY(ui.click(stage));
        QTRY_VERIFY(!repo->busy() && ui.item(row) && ui.item(row)->property("staged").toBool());
        QCOMPARE(git(project, {"diff", "--cached", "--name-only", "-z"}), path.toUtf8() + '\0');
        QVERIFY(ui.click("changeFilter"));
        QTRY_VERIFY(ui.item("option_staged"));
        QVERIFY(ui.click("option_staged"));
        QTRY_VERIFY(!repo->busy() && ui.item(row) && !ui.item("file_src/index.ts"));
        QVERIFY(ui.click("commit"));
        QTRY_VERIFY(ui.item("commitMessage") && ui.item("performGit"));
        QVERIFY(!ui.item("performGit")->isEnabled());
        QVERIFY(ui.type("commitMessage", "debounce search suggestions"));
        QTRY_VERIFY(ui.item("performGit")->isEnabled());
        QVERIFY(ui.capture("commit"));
        const auto reviewed = repo->commitRevision();

        // A refresh keeps the review valid until the staged contents change.
        repo->refresh();
        QTRY_VERIFY(!repo->busy());
        QVERIFY(ui.item("performGit")->isEnabled());
        QVERIFY(save(project + '/' + path, "replacement\n"));
        git(project, {"add", "--", path});
        repo->refresh();
        QTRY_VERIFY(!repo->busy());
        QTRY_VERIFY(!ui.item("performGit")->isEnabled());
        QCOMPARE(ui.item("commitMessage")->property("text").toString(), "debounce search suggestions");
        QSignalSpy refused(repo, &Repository::notice);
        repo->commit("stale confirmation", reviewed);
        QVERIFY(!repo->writing());
        QCOMPARE(refused.size(), 1);
        QVERIFY(save(project + '/' + path, edited));
        git(project, {"add", "--", path});
        QTest::keyClick(ui.view, Qt::Key_Escape);
        QTRY_VERIFY(!ui.item("commitMessage"));
        QCOMPARE(git(project, {"rev-parse", "HEAD"}).trimmed(), head);

        // A second edit is absent from the staged preview. Unstage must not add it.
        const auto later = edited + "// unstaged change\n";
        QVERIFY(save(project + '/' + path, later));
        repo->refresh();
        QTRY_VERIFY(!repo->busy() && ui.item(row) && ui.item(row)->property("unstaged").toBool());
        QVERIFY(ui.item(row)->property("staged").toBool());
        QCOMPARE(git(project, {"show", ":" + path}), edited);
        const auto unstageLabel = ui.item(row)->property("actionLabel").toString();
        QVERIFY(ui.click("changeFilter"));
        QTRY_VERIFY(ui.item("option_unstaged"));
        QVERIFY(ui.click("option_unstaged"));
        QTRY_VERIFY(ui.item(row) && ui.item("file_src/index.ts"));
        QVERIFY(ui.item(row)->property("actionLabel").toString() != unstageLabel);
        QVERIFY(ui.click(row));
        QTRY_VERIFY(!repo->busy() && ui.item("inspectorLines"));
        QCOMPARE(repo->preview()["mode"].toString(), "unstaged");
        QVERIFY(repo->preview()["text"].toString().contains("+// unstaged change"));
        QVERIFY(ui.click("changeFilter"));
        QTRY_VERIFY(ui.item("option_staged"));
        QVERIFY(ui.click("option_staged"));
        QTRY_VERIFY(!repo->busy() && ui.item(row) && !ui.item("file_src/index.ts"));
        QVERIFY(ui.item(row)->property("selected").toBool());
        QCOMPARE(ui.view->property("previewMode").toString(), "staged");
        QCOMPARE(repo->preview()["mode"].toString(), "staged");
        QVERIFY(repo->preview()["text"].toString().contains("+export const delay = 300"));
        QVERIFY(!repo->preview()["text"].toString().contains("unstaged change"));
        QVERIFY(ui.click(stage));
        QTRY_VERIFY(!repo->busy() && !ui.item(row));
        QCOMPARE(git(project, {"status", "--porcelain", "-z"}), status);
        QCOMPARE(git(project, {"show", ":" + path}), original);
        QFile workingFile(project + '/' + path);
        QVERIFY(workingFile.open(QIODevice::ReadOnly));
        QCOMPARE(workingFile.readAll(), later);
        workingFile.close();
        QVERIFY(save(project + '/' + path, edited));

        QVERIFY(ui.click("commits"));
        QTRY_VERIFY(ui.item("commit_0"));
        QVERIFY(ui.click("commit_0"));
        QTRY_VERIFY(!repo->busy() && ui.item("inspectorLines"));
        QCOMPARE(ui.view->property("previewMode").toString(), "commit");
        QCOMPARE(repo->preview()["path"].toString(), QString::fromLatin1(head));
        QCOMPARE(repo->preview()["files"].toList().size(), 3);
        QVERIFY(ui.capture("history"));

        QSignalSpy created(repo, &Repository::worktreeCreated);
        QVERIFY(ui.click("worktree"));
        QTRY_VERIFY(ui.item("branchName"));
        QVERIFY(ui.type("branchName", "topic/search"));
        QVERIFY(ui.capture("branch"));
        QVERIFY(ui.click("performGit"));
        QTRY_COMPARE(created.size(), 1);
        const auto target = created.first().first().toString();
        QTRY_COMPARE(repo->directory(), target);
        QTRY_VERIFY(!repo->busy() && !ui.item("branchName"));
        QCOMPARE(repo->branch(), "topic/search");
        QCOMPARE(git(target, {"branch", "--show-current"}).trimmed(), "topic/search");
        QCOMPARE(desk.current()["path"].toString(), target);
        QVERIFY(repo->changes().isEmpty());
        const auto newWorkspace = desk.current()["workspace"].toString();
        QVERIFY(newWorkspace != originalWorkspace);
        const auto newSession = desk.current()["id"].toString();
        QCOMPARE(desk.current()["name"].toString(), QFileInfo(target).fileName());
        QCOMPARE(desk.workspaces().size(), 2);

        QVERIFY(ui.click("filesTab"));
        QTRY_VERIFY(ui.item("directory_src/搜索"));
        if (!ui.item("directory_src/搜索")->property("expanded").toBool())
            QVERIFY(ui.click("directory_src/搜索"));
        QTRY_VERIFY(ui.item(row));
        QVERIFY(ui.click(row));
        QTRY_VERIFY(!repo->busy() && ui.item("inspectorLines"));
        QCOMPARE(ui.view->property("previewMode").toString(), "file");
        QCOMPARE(repo->preview()["text"].toByteArray(), original);
        QVERIFY(ui.capture("worktree"));

        QVERIFY(ui.click("session_" + originalSession));
        QTRY_VERIFY(!repo->busy() && repo->directory() == project);
        QCOMPARE(repo->branch(), "main");
        QCOMPARE(repo->changes().size(), 3);
        QCOMPARE(git(project, {"status", "--porcelain", "-z"}), status);
        QVERIFY(ui.click("session_" + newSession));
        QTRY_VERIFY(!repo->busy() && repo->directory() == target);
        QCOMPARE(repo->branch(), "topic/search");

        // A launch from the file manager waits until the Git form has closed.
        QVERIFY(ui.click("worktree"));
        QTRY_VERIFY(ui.item("branchName"));
        QVERIFY(ui.view->setProperty("requestedFolder", QUrl::fromLocalFile(project)));
        QCoreApplication::processEvents();
        QCOMPARE(repo->directory(), target);
        QTest::keyClick(ui.view, Qt::Key_Escape);
        QTRY_VERIFY(repo->directory() == project && !repo->busy());
        QCOMPARE(repo->branch(), "main");
        QCOMPARE(ui.warnings.size(), 0);
    }
};

int main(int argc, char **argv) {
    // Set up an isolated home before Qt constructs any GUI or settings objects.
    QTemporaryDir home;
    if (!home.isValid())
        return 1;
    for (auto key : {"HOME", "USERPROFILE", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME",
                     "XDG_RUNTIME_DIR", "GNUPGHOME"})
        qputenv(key, QFile::encodeName(home.path()));
    for (auto key : {"GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY",
                     "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_TEMPLATE_DIR", "GIT_CONFIG_PARAMETERS", "GIT_CONFIG_COUNT"})
        qunsetenv(key);
    qputenv("GIT_CONFIG_GLOBAL", QFile::encodeName(home.filePath("empty.gitconfig")));
    qputenv("GIT_CONFIG_NOSYSTEM", "1");
    qputenv("GIT_TERMINAL_PROMPT", "0");
    QGuiApplication app(argc, argv);
    QCoreApplication::setOrganizationName("RelayTests");
    QSettings::setDefaultFormat(QSettings::IniFormat);
    QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, home.path());
    setupUi();
    RepositoryUiTests tests;
    return QTest::qExec(&tests, argc, argv);
}

#include "repository_ui_tests.moc"
