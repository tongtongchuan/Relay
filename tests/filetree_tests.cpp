#include "models/filetree.h"
#include "rendering/diff/review.h"

#include <QAbstractItemModelTester>
#include <QSignalSpy>
#include <QTest>

namespace {
QVariant field(const FileTree &tree, int row, const QByteArray &name) {
    const auto role = tree.roleNames().key(name, -1);
    return tree.data(tree.index(row), role);
}

QStringList names(const FileTree &tree) {
    QStringList result;
    for (int i = 0; i < tree.rowCount(); ++i)
        result.append(field(tree, i, "name").toString());
    return result;
}

const QStringList files{
    "README.md", "packages/website/src/components/nested/code10.ts", "docs/guide.md",
    "packages/website/src/index.ts", "packages/website/src/components/nested/Code2.ts", "a.txt"};
}

class FileTreeTests final : public QObject {
    Q_OBJECT

private slots:
    void orderAndDepth() {
        FileTree tree;
        QAbstractItemModelTester tester(&tree, QAbstractItemModelTester::FailureReportingMode::QtTest);
        tree.load(files, {}, "file");
        QCOMPARE(names(tree), QStringList({"docs", "guide.md", "packages/website/src", "components/nested",
                                          "index.ts", "a.txt", "README.md"}));
        QCOMPARE(field(tree, 2, "path").toString(), "packages/website/src");
        QCOMPARE(field(tree, 2, "depth").toInt(), 0);
        QVERIFY(field(tree, 2, "folder").toBool());
        QVERIFY(field(tree, 2, "expanded").toBool());
        QCOMPARE(field(tree, 3, "depth").toInt(), 1);
        QVERIFY(!field(tree, 3, "expanded").toBool());
        QVERIFY(!field(tree, 4, "folder").toBool());
        QPersistentModelIndex readme = tree.index(6);
        QSignalSpy resets(&tree, &QAbstractItemModel::modelReset);
        tree.toggle(3);
        QCOMPARE(names(tree).mid(4, 2), QStringList({"Code2.ts", "code10.ts"}));
        QCOMPARE(field(tree, 4, "depth").toInt(), 2);
        QCOMPARE(field(tree, 4, "path").toString(), "packages/website/src/components/nested/Code2.ts");
        QCOMPARE(readme.row(), 8);
        tree.toggle(2);
        QCOMPARE(readme.row(), 4);
        tree.toggle(2);
        QCOMPARE(readme.row(), 8);
        QCOMPARE(resets.count(), 0);
        tree.toggle(-1);
        tree.toggle(tree.rowCount());
        tree.toggle(4);
        QCOMPARE(tree.rowCount(), 9);
    }

    void changesAndCounts() {
        FileTree tree;
        const QVariantList changes{
            QVariantMap{{"path", "src/assets/icon.png"}, {"status", "A"}, {"staged", true}, {"binary", true}},
            QVariantMap{{"path", "src/ui/main.cpp"}, {"status", "M"}, {"staged", true}, {"unstaged", true},
                        {"added", 7}, {"removed", 2}},
            QVariantMap{{"path", "src/old.cpp"}, {"status", "D"}, {"unstaged", true}, {"removed", 5}},
            QVariantMap{{"path", "new file"}, {"status", "?"}, {"unstaged", true}, {"added", 1}}};
        const QStringList tracked{"src/old.cpp", "src/ui/main.cpp", "README.md", "README.md"};
        tree.load(tracked, changes, "diff");
        QCOMPARE(names(tree), QStringList({"src", "assets", "icon.png", "ui", "main.cpp", "old.cpp", "new file"}));
        QCOMPARE(field(tree, 0, "added").toInt(), 7);
        QCOMPARE(field(tree, 0, "removed").toInt(), 7);
        QCOMPARE(field(tree, 0, "status").toString(), "M");
        QVERIFY(field(tree, 0, "staged").toBool());
        QVERIFY(field(tree, 0, "unstaged").toBool());
        QVERIFY(field(tree, 0, "binary").toBool());
        QCOMPARE(field(tree, 1, "status").toString(), "A");
        QVERIFY(field(tree, 1, "staged").toBool());
        QVERIFY(!field(tree, 1, "unstaged").toBool());
        QCOMPARE(field(tree, 5, "status").toString(), "D");
        QCOMPARE(field(tree, 6, "status").toString(), "?");

        tree.load(tracked, changes, "file");
        QCOMPARE(names(tree), QStringList({"src", "assets", "ui", "new file", "README.md"}));
        QCOMPARE(field(tree, 0, "removed").toInt(), 2);
        QVERIFY(field(tree, 4, "status").toString().isEmpty());
        tree.expandAll();
        QCOMPARE(names(tree), QStringList({"src", "assets", "icon.png", "ui", "main.cpp", "new file", "README.md"}));
        QCOMPARE(field(tree, 4, "status").toString(), "M");
    }

    void patchStatusesAndConflicts() {
        FileTree tree;
        auto patch = Review::files("--- a/dir/old\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\n"
                                   "--- /dev/null\n+++ b/dir/new\n@@ -0,0 +1 @@\n+new\n"
                                   "diff --git a/before b/dir/after\nrename from before\nrename to dir/after\n");
        patch << QVariantMap{{"path", "dir/conflict"}, {"status", "U"}};
        tree.load({}, patch, "diff");
        QCOMPARE(names(tree), QStringList({"dir", "after", "conflict", "new", "old"}));
        QCOMPARE(field(tree, 0, "status").toString(), "U");
        QCOMPARE(field(tree, 0, "added").toInt(), 1);
        QCOMPARE(field(tree, 0, "removed").toInt(), 1);
        QCOMPARE(field(tree, 1, "status").toString(), "R");
        QCOMPARE(field(tree, 3, "status").toString(), "A");
        QCOMPARE(field(tree, 4, "status").toString(), "D");
    }

    void searchAndRefresh() {
        FileTree tree;
        QAbstractItemModelTester tester(&tree, QAbstractItemModelTester::FailureReportingMode::QtTest);
        tree.load(files, {}, "file");
        tree.toggle(2);
        const auto collapsed = names(tree);
        QSignalSpy filters(&tree, &FileTree::filterChanged);
        tree.setFilter("NeStEd/coDe2");
        QCOMPARE(names(tree), QStringList({"packages/website/src", "components/nested", "Code2.ts"}));
        tree.setFilter("NeStEd/coDe2");
        QCOMPARE(filters.count(), 1);
        tree.collapseAll();
        QCOMPARE(tree.rowCount(), 1);
        tree.setFilter("nothing");
        QCOMPARE(tree.rowCount(), 0);
        tree.setFilter("");
        QCOMPARE(names(tree), collapsed);
        tree.load(files + QStringList{"packages/website/src/extra.ts"}, {}, "file");
        QCOMPARE(names(tree), collapsed);

        const QVariantList changes{QVariantMap{{"path", "packages/website/src/extra.ts"}, {"status", "A"}}};
        tree.load(files, changes, "diff");
        QCOMPARE(tree.rowCount(), 2);
        tree.collapseAll();
        tree.load(files, changes, "file");
        QCOMPARE(names(tree), collapsed);
        tree.expandAll();
        tree.load(files, changes, "diff");
        QCOMPARE(tree.rowCount(), 1);
        tree.load({}, {}, "file");
        QCOMPARE(tree.rowCount(), 0);
        tree.load(files, changes, "diff");
        QCOMPARE(tree.rowCount(), 2);
    }

    void compactFolderSplitsOnRefresh() {
        FileTree tree;
        tree.load({"pkg/app/src/a.qml"}, {}, "file");
        QCOMPARE(names(tree), QStringList({"pkg/app/src", "a.qml"}));
        tree.toggle(0);
        tree.load({"pkg/app/src/a.qml", "pkg/docs/guide.md"}, {}, "file");
        QCOMPARE(names(tree), QStringList({"pkg"}));
        tree.load({"pkg/app/src/a.qml"}, {}, "file");
        QCOMPARE(names(tree), QStringList({"pkg/app/src"}));
        tree.toggle(0);
        QCOMPARE(tree.rowCount(), 2);
    }

    void literalPaths() {
        FileTree tree;
        const QString literal = "目录/包含 空格/制\t表\n符.md";
        tree.load({"../outside", "a/../b", "/absolute", "empty/", "", "x//y", literal, literal}, {}, "file");
        QCOMPARE(names(tree), QStringList({"目录/包含 空格", "制\t表\n符.md"}));
        QCOMPARE(field(tree, 1, "path").toString(), literal);
        const QString deep = QString("level/").repeated(300);
        tree.load({deep + "file"}, {}, "file");
        QCOMPARE(tree.rowCount(), 2);
        QCOMPARE(field(tree, 0, "name").toString(), deep.chopped(1));
        QCOMPARE(field(tree, 1, "path").toString(), deep + "file");
    }

    void largeTree() {
        FileTree tree;
        QStringList paths;
        paths.reserve(30000);
        for (int i = 0; i < 30000; ++i)
            paths.append(QString("src/project%1/file%2.cpp").arg(i % 100).arg(i));
        tree.load(paths, {}, "file");
        QCOMPARE(tree.rowCount(), 101);
        QCOMPARE(field(tree, 3, "name").toString(), "project2");
        tree.expandAll();
        QCOMPARE(tree.rowCount(), 30101);
        tree.setFilter("FILE12345.CPP");
        QCOMPARE(names(tree), QStringList({"src", "project45", "file12345.cpp"}));
        tree.setFilter("");
        QCOMPARE(tree.rowCount(), 30101);
        tree.collapseAll();
        QCOMPARE(tree.rowCount(), 1);

        // A modified file can be outside the bounded ls-files result.
        const QVariantList changes{QVariantMap{{"path", "src/project33/outside.cpp"}, {"status", "M"}}};
        tree.load(paths, changes, "file");
        tree.expandAll();
        QCOMPARE(tree.rowCount(), 30101);
        tree.setFilter("outside.cpp");
        QCOMPARE(names(tree), QStringList({"src", "project33", "outside.cpp"}));
        QCOMPARE(field(tree, 2, "status").toString(), "M");
    }
};

QTEST_GUILESS_MAIN(FileTreeTests)
#include "filetree_tests.moc"
