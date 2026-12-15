#include "viewmodels/workspacefiles.h"
#include "rendering/preview.h"

#include <QDir>
#include <QFile>
#include <QScopeGuard>
#include <QTemporaryDir>
#include <QTest>
#include <QThreadPool>

namespace {
bool save(const QString &path, const QByteArray &bytes) {
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size();
}
}

class WorkspaceFilesTests : public QObject {
    Q_OBJECT
private slots:
    void localFolder() {
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto root = workspace.filePath("project");
        QVERIFY(QDir().mkpath(root + "/src/.git"));
        QVERIFY(save(root + "/src/.git/config", "metadata"));
        QVERIFY(save(root + "/.git", "invalid metadata"));
        QVERIFY(save(root + "/.env", "NAME=Relay"));
        QVERIFY(save(root + "/src/one 二.txt", "hello"));
        QVERIFY(save(workspace.filePath("outside"), "private"));
#ifdef Q_OS_UNIX
        QVERIFY(QFile::link(workspace.path(), root + "/loop"));
        QVERIFY(QFile::link(workspace.filePath("outside"), root + "/linked"));
#endif
        const auto path = qgetenv("PATH");
        const auto restore = qScopeGuard([&] { qputenv("PATH", path); });
        qputenv("PATH", QFile::encodeName(workspace.path()));
        WorkspaceFiles files;
        files.open(root);
        QTRY_VERIFY(!files.busy());
        QVERIFY2(files.error().isEmpty(), qPrintable(files.error()));
        QCOMPARE(files.paths(), QStringList({".env", "src/one 二.txt"}));
        files.inspect("src/one 二.txt");
        QTRY_VERIFY(!files.busy());
        QCOMPARE(files.preview()["text"].toString(), "hello");
        for (const auto &name : {"../outside", "src/../../outside", "/outside", "src/.git/config", ".git",
                                 "linked", "loop/outside", "src", "src/./one 二.txt"}) {
            files.inspect(name);
            QTRY_VERIFY(!files.busy());
            QVERIFY(!files.preview()["error"].toString().isEmpty());
            QVERIFY(files.preview()["text"].toString().isEmpty());
        }
    }

    void latestSelection() {
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto a = workspace.filePath("a");
        const auto b = workspace.filePath("b");
        QVERIFY(QDir().mkpath(a));
        QVERIFY(QDir().mkpath(b));
        QVERIFY(save(a + "/first", "old"));
        QVERIFY(save(b + "/last", "new"));
        WorkspaceFiles files;
        files.open(a);
        files.inspect("first");
        // Leave completion events from the first folder queued.
        QVERIFY(QThreadPool::globalInstance()->waitForDone(10000));
        files.open(b);
        files.inspect("missing");
        files.inspect("last");
        QTRY_VERIFY(!files.busy());
        QCOMPARE(files.paths(), QStringList{"last"});
        QCOMPARE(files.preview()["path"].toString(), "last");
        QCOMPARE(files.preview()["text"].toString(), "new");
        QVERIFY(save(b + "/last", "updated"));
        QVERIFY(save(b + "/another", ""));
        files.refresh();
        QTRY_VERIFY(!files.busy());
        QCOMPARE(files.paths(), QStringList({"another", "last"}));
        QCOMPARE(files.preview()["text"].toString(), "updated");
        files.inspect("another");
        QVERIFY(QThreadPool::globalInstance()->waitForDone(10000));
        files.inspect({});
        QCoreApplication::processEvents();
        QVERIFY(files.preview().isEmpty());
        files.open(workspace.filePath("missing"));
        QTRY_VERIFY(!files.busy());
        QVERIFY(files.paths().isEmpty());
        QVERIFY(!files.error().isEmpty());
        files.open({});
        QVERIFY(files.error().isEmpty());
        QVERIFY(!files.busy());
    }

    void boundedPreview() {
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        QVERIFY(save(workspace.filePath("binary"), QByteArray("abc\0", 4)));
        QVERIFY(save(workspace.filePath("many"), QByteArray("line\n").repeated(12000)));
        QVERIFY(save(workspace.filePath("large"), QByteArray(1024 * 1024, 'z')));
        WorkspaceFiles files;
        files.open(workspace.path());
        files.inspect("binary");
        QTRY_VERIFY(!files.busy());
        QVERIFY(files.preview()["binary"].toBool());
        QVERIFY(files.preview()["text"].toString().isEmpty());
        files.inspect("many");
        QTRY_VERIFY(!files.busy());
        QVERIFY(files.preview()["truncated"].toBool());
        QCOMPARE(files.preview()["text"].toString().count('\n'), PreviewLimits::maxLines);
        files.inspect("large");
        QTRY_VERIFY(!files.busy());
        QVERIFY(files.preview()["truncated"].toBool());
        QCOMPARE(files.preview()["text"].toString().size(), PreviewLimits::maxBytes);
    }
};

QTEST_GUILESS_MAIN(WorkspaceFilesTests)
#include "workspace_files_tests.moc"
