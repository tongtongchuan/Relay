#include "models/filetree.h"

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
        tree.load(files);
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

    void searchAndRefresh() {
        FileTree tree;
        QAbstractItemModelTester tester(&tree, QAbstractItemModelTester::FailureReportingMode::QtTest);
        tree.load(files);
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
        tree.load(files + QStringList{"packages/website/src/extra.ts"});
        QCOMPARE(names(tree), collapsed);

        tree.load({});
        QCOMPARE(tree.rowCount(), 0);
        tree.load(files);
        QCOMPARE(tree.rowCount(), 7);
    }

    void compactFolderSplitsOnRefresh() {
        FileTree tree;
        tree.load({"pkg/app/src/a.qml"});
        QCOMPARE(names(tree), QStringList({"pkg/app/src", "a.qml"}));
        tree.toggle(0);
        tree.load({"pkg/app/src/a.qml", "pkg/docs/guide.md"});
        QCOMPARE(names(tree), QStringList({"pkg"}));
        tree.load({"pkg/app/src/a.qml"});
        QCOMPARE(names(tree), QStringList({"pkg/app/src"}));
        tree.toggle(0);
        QCOMPARE(tree.rowCount(), 2);
    }

    void literalPaths() {
        FileTree tree;
        const QString literal = "目录/包含 空格/制\t表\n符.md";
        tree.load({"../outside", "a/../b", "/absolute", "empty/", "", "x//y", literal, literal});
        QCOMPARE(names(tree), QStringList({"目录/包含 空格", "制\t表\n符.md"}));
        QCOMPARE(field(tree, 1, "path").toString(), literal);
        const QString deep = QString("level/").repeated(300);
        tree.load({deep + "file"});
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
        tree.load(paths);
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

        tree.load(paths + QStringList{"limit.txt"});
        tree.expandAll();
        QCOMPARE(tree.rowCount(), 30101);
        tree.setFilter("limit.txt");
        QCOMPARE(tree.rowCount(), 0);
    }
};

QTEST_MAIN(FileTreeTests)
#include "filetree_tests.moc"
