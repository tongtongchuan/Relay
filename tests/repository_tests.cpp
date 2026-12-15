#include "core/git/repository.h"

#include <QDir>
#include <QFile>
#include <QProcess>
#include <QScopeGuard>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTest>

namespace {
bool save(const QString &path, const QByteArray &content) {
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(content) == content.size();
}

QVariantMap findChange(const Repository &repository, const QString &path) {
    for (const auto &entry : repository.changes()) {
        const auto file = entry.toMap();
        if (file["path"] == path)
            return file;
    }
    return {};
}
} // namespace

class RepositoryTests : public QObject {
    Q_OBJECT
    QTemporaryDir temp;
    QString project;

    QByteArray git(const QStringList &args, const QByteArray &input = {}) {
        QProcess process;
        process.setWorkingDirectory(project);
        process.start("git", args);
        if (!input.isEmpty())
            process.write(input);
        process.closeWriteChannel();
        if (!process.waitForFinished(5000) || process.exitCode() != 0) {
            const auto error = process.readAllStandardError();
            QTest::qFail(error.constData(), __FILE__, __LINE__);
        }
        return process.readAllStandardOutput();
    }

    void seed() {
        // A disposable history fixture, independent of the user's signing setup.
        git({"fast-import", "--quiet"},
            "commit refs/heads/main\n"
            "committer Relay Tests <tests@example.test> 1700000000 +0000\n"
            "data 5\nhello\n"
            "M 100644 inline src/item.txt\n"
            "data 4\none\n\n"
            "M 100644 inline outside.txt\n"
            "data 4\ntwo\n\n"
            "done\n");
        git({"checkout", "HEAD", "--", "."});
    }

private slots:
    void initTestCase() {
        QVERIFY(temp.isValid());
        if (QStandardPaths::findExecutable("git").isEmpty())
            QSKIP("Git not installed");
        qputenv("GIT_CONFIG_GLOBAL", temp.filePath("empty.config").toUtf8());
        qputenv("GIT_CONFIG_NOSYSTEM", "1");
        qputenv("GNUPGHOME", temp.filePath("keys").toUtf8());
        for (auto key : {"GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE"})
            qunsetenv(key);
    }

    void init() {
        project = temp.filePath(QString::fromLatin1(QTest::currentTestFunction())
                                + QString::fromLatin1(QTest::currentDataTag()) + " 项目");
        QVERIFY(QDir().mkpath(project));
        git({"init", "--initial-branch=main"});
        git({"config", "user.name", "Relay Tests"});
        git({"config", "user.email", "tests@example.test"});
        git({"config", "core.autocrlf", "false"});
        git({"config", "gpg.program", temp.filePath("no-such-program")});
    }

    void ordinaryFolderAndStaleReads() {
        const auto folder = temp.filePath("ordinary");
        QVERIFY(QDir().mkpath(folder + "/sub"));
        QVERIFY(save(folder + "/sub/test", "content"));
        QVERIFY(save(folder + "/.env.example", "example"));
        QVERIFY(save(temp.filePath("outside"), "out"));
        Repository repo;
        repo.open(project);
        repo.refresh();
        repo.open(folder);
        repo.inspect(".env.example", "file");
        repo.inspect("sub/test", "file");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.isGit());
        QVERIFY(repo.error().isEmpty());
        QCOMPARE(repo.files(), QStringList({".env.example", "sub/test"}));
        QCOMPARE(repo.preview().value("text").toString(), "content");

        for (const auto &invalid : QStringList{"../outside", "sub/../.env.example", temp.filePath("outside")}) {
            repo.inspect(invalid, "file");
            QTRY_VERIFY(!repo.busy());
            QVERIFY(!repo.preview().value("error").toString().isEmpty());
            QVERIFY(repo.preview().value("text").toString().isEmpty());
        }
#ifdef Q_OS_UNIX
        QVERIFY(QFile::link(temp.filePath("outside"), folder + "/link"));
        repo.inspect("link", "file");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.preview().value("error").toString().isEmpty());
#endif
        repo.open(temp.filePath("absent"));
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        repo.open(project);
        repo.open({});
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.files().isEmpty());
        QVERIFY(repo.preview().isEmpty());
        QVERIFY(!repo.isGit());
    }

    void initialBranchAndLiteralPaths() {
        QStringList paths{"[x].txt", "x.txt", QStringLiteral("\uFEFFx.txt"), "文 件.cpp", "--look-like-options"};
#ifndef Q_OS_WIN
        paths << "tab\tline\nhere.txt" << ":(glob)*.txt";
#endif
        for (const QString &path : paths)
            QVERIFY(save(project + '/' + path, "new\nline"));
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QVERIFY(repo.isGit());
        QCOMPARE(repo.branch(), "main");
        QCOMPARE(repo.branches(), QStringList{"main"});
        QVERIFY(repo.commits().isEmpty());
        QCOMPARE(repo.changes().size(), paths.size());

        for (const QString &path : paths) {
            QVERIFY(repo.files().contains(path));
            const auto entry = findChange(repo, path);
            QCOMPARE(entry["status"].toString(), "?");
            QCOMPARE(entry["added"].toInt(), 2);
            repo.inspect(path, "diff");
            QTRY_VERIFY(!repo.busy());
            QVERIFY(repo.preview().value("text").toString().contains("+new\n+line\n"));
            QCOMPARE(repo.preview().value("lines").toList().size(), 3);
            repo.setStaged(path, true);
            QVERIFY(repo.writing());
            QTRY_VERIFY(!repo.busy());
            QVERIFY(!repo.writing());
            QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
            QCOMPARE(git({"ls-files", "-z"}), path.toUtf8() + '\0');
            QVERIFY(findChange(repo, path)["staged"].toBool());
            QCOMPARE(findChange(repo, path)["added"].toInt(), 2);
            repo.setStaged(path, false);
            QTRY_VERIFY(!repo.busy());
            QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
            QVERIFY(git({"ls-files", "-z"}).isEmpty());
            QVERIFY(QFileInfo::exists(project + '/' + path));
        }
    }

    void staleFileCannotStageOrUnstageItsReplacementDirectory() {
        seed();
        const QString path = "outside.txt";
        const QString file = project + '/' + path;
        QVERIFY(save(file, "work in progress\n"));
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY(findChange(repo, path)["unstaged"].toBool());

        // A literal pathspec still matches every child if a file became a directory.
        QVERIFY(QFile::rename(file, file + ".backup"));
        QVERIFY(QDir().mkpath(file));
        QVERIFY(save(file + "/private.txt", "not selected\n"));
        repo.setStaged(path, true);
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        QVERIFY(git({"diff", "--cached", "--name-only", "-z"}).isEmpty());

        git({"add", "--", path});
        const auto index = git({"write-tree"});
        // Even if the directory disappears from disk, its children still
        // exist in the index and must not be unstaged by the original action.
        QVERIFY(QDir().rename(file, file + ".nested"));
        repo.setStaged(path, false);
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        QCOMPARE(git({"write-tree"}), index);
    }

#ifdef Q_OS_UNIX
    void redirectedSelectionCannotReadOrStageAnotherFolder() {
        seed();
        QVERIFY(save(project + "/src/item.txt", "edited\n"));
        QVERIFY(QDir().mkpath(project + "/other"));
        QVERIFY(save(project + "/other/item.txt", "another file\n"));
        Repository repo;
        repo.open(project + "/src");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(findChange(repo, "item.txt")["unstaged"].toBool());
        QVERIFY(QDir().rename(project + "/src", project + "/old"));
        QVERIFY(QFile::link(project + "/other", project + "/src"));
        repo.inspect("item.txt", "file");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.preview()["error"].toString().isEmpty());
        QVERIFY(repo.preview()["text"].toString().isEmpty());
        repo.setStaged("item.txt", true);
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        QVERIFY(git({"diff", "--cached", "--name-only", "-z"}).isEmpty());
    }

    void colonPrefixedProjectStillGetsSiblingWorktree() {
        seed();
        const auto path = temp.path() + "/:project";
        QVERIFY(QDir().rename(project, path));
        Repository repo;
        QSignalSpy created(&repo, &Repository::worktreeCreated);
        repo.open(path);
        QTRY_VERIFY(!repo.busy());
        repo.createWorktree("topic");
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QCOMPARE(created.size(), 1);
        QCOMPARE(created.first().first().toString(), QFileInfo(path).canonicalFilePath() + "-topic");
        QVERIFY(QFileInfo::exists(path + "-topic/src/item.txt"));
    }
#endif

    void historyAndPartialChanges() {
        seed();
        const QString path = "src/item.txt";
        git({"branch", "topic"});
        QVERIFY(save(project + '/' + path, "one\ntwo\n"));
        git({"add", "--", path});
        QVERIFY(save(project + '/' + path, "one\ntwo\nthree\n"));
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QVERIFY(repo.branches().contains("topic"));
        QCOMPARE(repo.commits().size(), 1);
        const auto head = repo.commits().first().toMap();
        QCOMPARE(head["subject"].toString(), "hello");
        QCOMPARE(head["author"].toString(), "Relay Tests");

        const auto entry = findChange(repo, path);
        QVERIFY(entry["staged"].toBool());
        QVERIFY(entry["unstaged"].toBool());
        QCOMPARE(entry["added"].toInt(), 2);
        repo.inspect(path, "staged");
        QTRY_VERIFY(!repo.busy());
        const auto staged = repo.preview().value("text").toString();
        QVERIFY(staged.contains("+two"));
        QVERIFY(!staged.contains("+three"));
        repo.inspect(path, "unstaged");
        QTRY_VERIFY(!repo.busy());
        const auto unstaged = repo.preview().value("text").toString();
        QVERIFY(unstaged.contains("+three"));
        QVERIFY(!unstaged.contains("+two"));

        repo.inspect(head["id"].toString(), "commit");
        QTRY_VERIFY(!repo.busy());
        QCOMPARE(repo.preview().value("files").toList().size(), 2);
        repo.inspect("--version", "commit");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.preview().value("error").toString().isEmpty());

        repo.open(project + "/src");
        QTRY_VERIFY(!repo.busy());
        QCOMPARE(repo.files(), QStringList{"item.txt"});
        QCOMPARE(findChange(repo, "item.txt")["added"].toInt(), 2);
        repo.inspect("item.txt", "diff");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("text").toString().contains("+three"));
        repo.commit("unsafe from subdirectory");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        repo.setStaged("item.txt", false);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QVERIFY(!findChange(repo, "item.txt")["staged"].toBool());
    }

    void literalDetachedBranch() {
        seed();
        git({"switch", "-c", "(detached)"});
        QVERIFY(save(project + "/outside.txt", "edit\n"));
        git({"add", "outside.txt"});
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QCOMPARE(repo.branch(), "(detached)");
    }

#ifdef Q_OS_UNIX
    void indexChangesDuringScan() {
        seed();
        QVERIFY(save(project + "/outside.txt", "reviewed\n"));
        git({"add", "outside.txt"});
        QVERIFY(save(project + "/src/item.txt", "late\n"));

        // Stage a second path between porcelain status and the end of the scan.
        const auto original = QStandardPaths::findExecutable("git");
        const auto wrapper = temp.filePath("git");
        QVERIFY(save(wrapper, R"(#!/bin/sh
for arg in "$@"; do
    if [ "$arg" = for-each-ref ]; then
        "$RELAY_TEST_GIT" add -- src/item.txt || exit 1
    fi
done
exec "$RELAY_TEST_GIT" "$@"
)"));
        QVERIFY(QFile::setPermissions(wrapper, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner));
        const auto path = qgetenv("PATH");
        const auto restore = qScopeGuard([&] {
            qputenv("PATH", path);
            qunsetenv("RELAY_TEST_GIT");
        });
        qputenv("RELAY_TEST_GIT", QFile::encodeName(original));
        qputenv("PATH", QFile::encodeName(temp.path()) + ':' + path);
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QCOMPARE(git({"diff", "--cached", "--name-only"}), "outside.txt\nsrc/item.txt\n");
        QVERIFY(findChange(repo, "outside.txt")["staged"].toBool());
        QVERIFY(findChange(repo, "src/item.txt")["staged"].toBool());
    }
#endif

    void staleCommitTarget_data() {
        QTest::addColumn<QString>("operation");
        for (const char *operation : {"branch", "same-tree", "detach", "attach", "unborn"})
            QTest::newRow(operation) << QString::fromLatin1(operation);
    }

    void staleCommitTarget() {
        QFETCH(QString, operation);
        if (operation != "unborn")
            seed();
        if (operation == "attach")
            git({"switch", "--detach"});
        QVERIFY(save(project + "/stage.txt", "reviewed\n"));
        git({"add", "stage.txt"});
        Repository repo;
        QSignalSpy committed(&repo, &Repository::committed);
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        const auto index = git({"write-tree"});
        if (operation == "branch")
            git({"switch", "-c", "other"});
        else if (operation == "same-tree")
            git({"fast-import", "--quiet"},
                "commit refs/heads/main\ncommitter Relay Tests <tests@example.test> 1700000001 +0000\n"
                "data 5\nlater\nfrom refs/heads/main^0\ndone\n");
        else if (operation == "detach")
            git({"switch", "--detach"});
        else if (operation == "attach")
            git({"switch", "main"});
        else
            git({"symbolic-ref", "HEAD", "refs/heads/other"});
        QCOMPARE(git({"write-tree"}), index);
        repo.commit("wrong target");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(committed.isEmpty());
        // Detect the mismatch before the (deliberately unavailable) signer.
        QVERIFY2(repo.error().contains("HEAD"), qPrintable(repo.error()));
        QCOMPARE(git({"write-tree"}), index);
    }

    void signedCommitFailurePreservesIndex() {
        seed();
        QVERIFY(save(project + "/outside.txt", "staged\n"));
        git({"add", "--", "outside.txt"});
        const auto head = git({"rev-parse", "HEAD"});
        const auto index = git({"write-tree"});
        Repository repo;
        QSignalSpy notices(&repo, &Repository::notice);
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        repo.commit("  ");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        repo.commit("must not fall back");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        QCOMPARE(notices.size(), 2);
        QCOMPARE(git({"rev-parse", "HEAD"}), head);
        QCOMPARE(git({"write-tree"}), index);
    }

    void signedCommitUsesOnlyTheIndex() {
        const auto gpg = QStandardPaths::findExecutable("gpg");
        if (gpg.isEmpty())
            QSKIP("OpenPGP signer not installed");
        // Use a disposable keyring. Do not prompt for, or use, a developer's key.
        const auto home = temp.filePath("keys");
        QVERIFY(QDir().mkpath(home));
        QFile::setPermissions(home, QFile::ReadOwner | QFile::WriteOwner | QFile::ExeOwner);
        QProcess setup;
        setup.start(gpg, {"--no-options", "--homedir", home, "--batch", "--pinentry-mode", "loopback",
                          "--passphrase", "", "--quick-gen-key", "Relay Tests <tests@example.test>",
                          "ed25519", "sign", "0"});
        if (!setup.waitForFinished(10000) || setup.exitCode())
            QSKIP("Cannot create a disposable OpenPGP key");
        git({"config", "gpg.program", gpg});
        git({"config", "user.signingkey", "tests@example.test"});
        QVERIFY(save(project + "/selected", "index\n"));
        QVERIFY(save(project + "/keep", "other\n"));
        Repository repo;
        QSignalSpy committed(&repo, &Repository::committed);
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        repo.setStaged("selected", true);
        QTRY_VERIFY(!repo.busy());
        QVERIFY(save(project + "/selected", "local\nsecond\n"));
        repo.refresh();
        QTRY_VERIFY(!repo.busy());
        QCOMPARE(findChange(repo, "selected")["added"].toInt(), 2);
        repo.inspect("selected", "diff");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("text").toString().contains("+local\n+second"));
        repo.inspect("selected", "staged");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("text").toString().contains("+index"));
        // A separate process stages another file after the user last reviewed
        // the index. A stale click must not commit those extra changes.
        git({"add", "--", "keep"});
        repo.commit("stale");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.error().isEmpty());
        QVERIFY(committed.isEmpty());
        git({"rm", "--cached", "--", "keep"});
        repo.refresh();
        QTRY_VERIFY(!repo.busy());
        repo.commit("初次提交\n\nBody");
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QCOMPARE(committed.size(), 1);
        git({"verify-commit", "HEAD"});
        QCOMPARE(git({"show", "HEAD:selected"}), "index\n");
        QCOMPARE(repo.commits().size(), 1);
        QCOMPARE(repo.commits().first().toMap()["subject"].toString(), "初次提交");
        QVERIFY(!findChange(repo, "selected")["staged"].toBool());
        QVERIFY(findChange(repo, "selected")["unstaged"].toBool());
        QCOMPARE(findChange(repo, "keep")["status"].toString(), "?");

        // A gitlink is signed even when the user's Git display settings hide it.
        git({"config", "diff.ignoreSubmodules", "all"});
        git({"config", "diff.submodule", "log"});
        git({"add", "keep"});
        repo.refresh();
        QTRY_VERIFY(!repo.busy());
        const auto reviewed = repo.commitRevision();
        const auto head = QString::fromLatin1(git({"rev-parse", "HEAD"}).trimmed());
        git({"update-index", "--add", "--cacheinfo", "160000," + head + ",dep"});
        repo.commit("unexpected gitlink");
        QTRY_VERIFY(!repo.busy());
        QCOMPARE(committed.size(), 1);
        QCOMPARE(git({"rev-parse", "HEAD"}).trimmed(), head.toLatin1());
        repo.refresh();
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.commitRevision() != reviewed);
        QVERIFY(findChange(repo, "dep")["staged"].toBool());
        repo.inspect("dep", "staged");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview()["text"].toString().contains("Subproject commit " + head));
        repo.commit("include reviewed gitlink");
        QTRY_VERIFY(!repo.busy());
        QCOMPARE(committed.size(), 2);
        git({"verify-commit", "HEAD"});
        QCOMPARE(git({"rev-parse", "HEAD:dep"}).trimmed(), head.toLatin1());
    }

    void stagedDeletionWithUntrackedCopy() {
        seed();
        git({"rm", "--cached", "--", "outside.txt"});
        QVERIFY(save(project + "/outside.txt", "replacement\n"));
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        const auto file = findChange(repo, "outside.txt");
        QVERIFY(file["staged"].toBool() && file["unstaged"].toBool());
        QCOMPARE(file["status"].toString(), "D");
        QCOMPARE(file["worktreeStatus"].toString(), "?");
        QVERIFY(repo.files().contains("outside.txt"));
        repo.inspect("outside.txt", "staged");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview()["text"].toString().contains("-two\n"));
        QVERIFY(!repo.preview()["text"].toString().contains("replacement"));
        repo.inspect("outside.txt", "unstaged");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview()["text"].toString().contains("+replacement\n"));
    }

    void renameAndDelete() {
        seed();
        git({"mv", "outside.txt", "renamed file.txt"});
        git({"rm", "src/item.txt"});
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QCOMPARE(findChange(repo, "renamed file.txt")["status"].toString(), "R");
        QCOMPARE(findChange(repo, "src/item.txt")["status"].toString(), "D");
        QCOMPARE(findChange(repo, "src/item.txt")["removed"].toInt(), 1);
        repo.inspect("renamed file.txt", "diff");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("text").toString().contains("rename to"));
        repo.setStaged("renamed file.txt", false);
        QTRY_VERIFY(!repo.busy());
        QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
        QVERIFY(QFileInfo::exists(project + "/renamed file.txt"));
        QCOMPARE(git({"diff", "--cached", "--name-only"}), "src/item.txt\n");
    }

    void binaryAndLargeFiles() {
        QVERIFY(save(project + "/binary", QByteArray("abc\0", 4)));
        QVERIFY(save(project + "/many", QByteArray("line\n").repeated(12000)));
        QVERIFY(save(project + "/large", QByteArray(1024 * 1024, 'z')));
        Repository repo;
        repo.open(project);
        QTRY_VERIFY(!repo.busy());
        QVERIFY(findChange(repo, "binary")["binary"].toBool());
        repo.inspect("binary", "file");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("binary").toBool());
        QVERIFY(repo.preview().value("text").toString().isEmpty());
        repo.inspect("many", "diff");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("truncated").toBool());
        QCOMPARE(repo.preview().value("lines").toList().size(), 6001);
        repo.inspect("large", "file");
        QTRY_VERIFY(!repo.busy());
        QVERIFY(repo.preview().value("truncated").toBool());
        QCOMPARE(repo.preview().value("text").toString().size(), 512 * 1024);
    }

    void siblingWorktrees() {
        seed();
        git({"branch", "existing"});
        Repository repo;
        QSignalSpy created(&repo, &Repository::worktreeCreated);
        repo.open(project);
        QTRY_VERIFY(!repo.busy());

        QVERIFY(save(project + "-collision", "do not replace"));
        for (auto branch : {"--danger", "../outside", "@{-1}", "collision", "main"}) {
            repo.createWorktree(branch);
            QTRY_VERIFY(!repo.busy());
            QVERIFY(!repo.error().isEmpty());
            QVERIFY(created.isEmpty());
        }
        for (auto branch : {QString("feature/new"), QString("existing")}) {
            repo.createWorktree(branch);
            QTRY_VERIFY(!repo.busy());
            QVERIFY2(repo.error().isEmpty(), qPrintable(repo.error()));
            QCOMPARE(created.size(), 1);
            const auto arguments = created.takeFirst();
            QCOMPARE(arguments.at(1).toString(), project);
            QVERIFY(arguments.at(2).toBool());
            const QString target = arguments.first().toString();
            // The worktree is placed beside the canonical Git root. Compare canonical
            // parents because the temporary directory may be reached through a symlink.
            QCOMPARE(QFileInfo(QFileInfo(target).absolutePath()).canonicalFilePath(),
                     QFileInfo(QFileInfo(project).absolutePath()).canonicalFilePath());
            QVERIFY(QFileInfo::exists(target + "/src/item.txt"));
            QCOMPARE(git({"-C", target, "branch", "--show-current"}).trimmed(), branch.toUtf8());
        }
        QCOMPARE(git({"branch", "--show-current"}).trimmed(), "main");

        QSignalSpy notices(&repo, &Repository::notice);
        repo.createWorktree("background");
        repo.open({});
        QTRY_VERIFY(!repo.busy());
        QVERIFY(!repo.isGit());
        QVERIFY(notices.isEmpty());
        QCOMPARE(created.size(), 1);
        QCOMPARE(created.first().at(1).toString(), project);
        QVERIFY(QFileInfo::exists(created.first().first().toString() + "/outside.txt"));
    }
};

QTEST_GUILESS_MAIN(RepositoryTests)
#include "repository_tests.moc"
