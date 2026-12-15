#include "workbenchwindow.h"

#include <QDir>
#include <QFile>
#include <QQuickItem>
#include <QQuickWindow>
#include <QTemporaryDir>
#include <QTest>

namespace {
bool save(const QString &fileName, const QByteArray &content) {
    QFile file(fileName);
    return file.open(QIODevice::WriteOnly) && file.write(content) == content.size();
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
};
} // namespace

class WorkspaceFilesUiTests : public QObject {
    Q_OBJECT
private slots:
    void workflow_data() {
        QTest::addColumn<QString>("locale");
        QTest::newRow("zh_CN") << QString("zh_CN");
        QTest::newRow("en") << QString("en");
    }

    void agentChanges_data() { workflow_data(); }

    void agentChanges() {
        QFETCH(QString, locale);
        const bool zh = locale == "zh_CN";
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto folder = workspace.filePath("Atlas");
        for (const auto &dir : {"src", "tests", "docs"})
            QVERIFY(QDir().mkpath(folder + "/" + dir));
        for (const auto &path : {"docs/api.md", "src/client.ts", "src/index.ts", "tests/search.test.ts",
                                 "package.json", "README.md", "tsconfig.json"})
            QVERIFY(save(folder + "/" + path, ""));
        QVERIFY(save(folder + "/src/search.ts", "const delay = 400"));
        const auto db = workspace.filePath("sessions.sqlite");
        qint64 active, other;
        {
            Store seed(db);
            const auto entry = seed.openWorkspace(QFileInfo(folder).canonicalFilePath());
            active = entry["id"].toLongLong();
            other = seed.newSession(entry["workspace"].toLongLong(), "Pi")["id"].toLongLong();
            seed.rename(other, zh ? "整理接口文档" : "Update API docs");
            seed.rename(active, zh ? "优化搜索建议" : "Fix suggestions");
            seed.pin(active, true);
            seed.configure(active, {}, {}, true);
            seed.select(active);
            seed.addMessage(active, "user", zh ? "为什么快速输入时，搜索建议有时会显示上一个关键词的结果？"
                                               : "Why do suggestions sometimes show results for my previous search?");
            seed.addMessage(active, "assistant",
                            zh ? "每次输入都会发起一次请求。旧请求如果晚于新请求返回，就会覆盖最新的搜索建议。"
                               : "Each keystroke starts a request. A slow response can arrive after a newer one "
                                 "and overwrite the suggestions.");
            seed.addMessage(active, "user", zh ? "加 250 毫秒防抖，取消过期请求，再补一个回归测试。"
                                               : "Debounce input by 250 ms, cancel stale requests and add a regression test.");
            seed.addMessage(active, "terminal", "npm test -- search", "6 tests passed", "completed");
            seed.addMessage(active, "assistant",
                            zh ? "已更新 `src/search.ts`。停止输入 **250 毫秒** 后才会发起请求。\n\n"
                                 "- 输入变化时立即取消上次请求。\n- 清空输入框时移除所有建议。\n\n"
                                 "新增的测试模拟了旧请求延迟返回的情况。6 项搜索测试全部通过。"
                               : "Updated `src/search.ts` to wait **250 ms** after the last keystroke.\n\n"
                                 "- Typing cancels the previous request.\n- Clearing the field removes all suggestions.\n\n"
                                 "The new test covers a late response. All six search tests passed.");
            TurnChanges changes;
            changes.patch = "--- a/old.ts\n+++ b/old.ts\n@@ -1 +1 @@\n-old\n+earlier\n";
            QVERIFY(seed.saveTurn(active, changes, false));
            changes.patch = "--- a/src/search.ts\n+++ b/src/search.ts\n@@ -1 +1,3 @@\n-lookup(query)\n"
                            "+request?.abort()\n+clearTimeout(timer)\n+timer = setTimeout(() => lookup(query), 250)\n"
                            "--- a/tests/search.test.ts\n+++ b/tests/search.test.ts\n@@ -0,0 +1,2 @@\n"
                            "+await staleResponse()\n+expect(results()).toEqual(latest)\n";
            changes.success = true;
            QVERIFY(seed.saveTurn(active, changes, false));
        }
        Language language(false, locale);
        Workbench desk(db);
        Window ui(desk, language);
        QVERIFY(ui.view);
        QTRY_VERIFY(ui.item("viewChanges") && ui.item("file_src/search.ts"));
        QCOMPARE(desk.changes().size(), 2);
        if (qEnvironmentVariableIsSet("RELAY_CAPTURE")) {
            QTest::qWait(120);
            QVERIFY(ui.view->grabWindow().save("workspace-" + locale + ".png"));
        }

        QVERIFY(ui.click("viewChanges"));
        QTRY_VERIFY(ui.item("inspectorLines"));
        QCOMPARE(ui.view->property("previewPath").toString(), "src/search.ts");
        QVERIFY(ui.view->property("preview").toMap()["text"].toString().contains("250"));
        QVERIFY(ui.click("file_src/search.ts"));
        QTRY_COMPARE(ui.view->property("preview").toMap()["text"].toString(), "const delay = 400");
        QVERIFY(ui.click("closePreview"));
        QVERIFY(ui.click("viewChanges"));
        QVERIFY(ui.click("session_" + QString::number(other)));
        QTRY_COMPARE(ui.view->property("page").toString(), "chat");
        QVERIFY(!ui.item("viewChanges"));
        QVERIFY(ui.click("session_" + QString::number(active)));
        QTRY_VERIFY(ui.item("viewChanges"));
        QVERIFY(ui.click("viewChanges"));
        QTRY_VERIFY(ui.view->property("preview").toMap()["text"].toString().contains("250"));
        QCOMPARE(ui.warnings.size(), 0);
    }

    void workflow() {
        QFETCH(QString, locale);
        QTemporaryDir workspace;
        QVERIFY(workspace.isValid());
        const auto folder = workspace.filePath("Atlas");
        QVERIFY(QDir().mkpath(folder + "/src"));
        const auto project = QFileInfo(folder).canonicalFilePath();
        QVERIFY(save(project + "/.git", "unreadable metadata"));
        QVERIFY(save(project + "/README.md", "# Atlas"));
        QVERIFY(save(project + "/src/count.ts", "export const count = 1"));
        Language language(false, locale);
        Workbench desk(":memory:");
        auto *files = desk.workspaceFiles();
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
        QTRY_COMPARE(files->directory(), project);
        QTRY_VERIFY(!files->busy());
        QVERIFY(files->error().isEmpty());
        QVERIFY(!ui.item("commit"));
        QVERIFY(!ui.item("worktree"));
        QVERIFY(!ui.item("changesTab"));
        QVERIFY(!ui.item("commits"));
        QVERIFY(!ui.item("viewChanges"));
        QTRY_VERIFY(ui.item("file_src/count.ts"));
        QVERIFY(ui.click("filterFiles"));
        QTRY_VERIFY(ui.item("fileFilter"));
        ui.item("fileFilter")->setProperty("text", "count");
        QTRY_VERIFY(!ui.item("file_README.md"));
        QVERIFY(ui.click("filterFiles"));
        QTRY_VERIFY(ui.item("file_README.md"));
        QVERIFY(ui.click("file_src/count.ts"));
        QTRY_VERIFY(ui.item("inspectorLines") && !files->busy());
        QCOMPARE(files->preview()["text"].toString(), "export const count = 1");
        QVERIFY(save(project + "/src/count.ts", "export const count = 2"));
        QTest::keyClick(ui.view, Qt::Key_F5);
        QTRY_COMPARE(files->preview()["text"].toString(), "export const count = 2");
        QVERIFY(ui.click("referenceFile"));
        QTRY_COMPARE(desk.current()["draft"].toString(), "@src/count.ts ");
        QVERIFY(ui.click("editor"));
        QTest::keyClick(ui.view, Qt::Key_End);
        for (const auto key : QByteArray("@READ"))
            QTest::keyClick(ui.view, key);
        QTRY_VERIFY(ui.item("completion"));
        QTest::keyClick(ui.view, Qt::Key_Return);
        QTRY_VERIFY(desk.current()["draft"].toString().contains("@README.md "));
        QVERIFY(ui.click("file_README.md"));
        QTRY_VERIFY(ui.item("inspectorLines"));
        const auto session = desk.current()["id"].toString();
        QVERIFY(ui.click("newSession_" + desk.current()["workspace"].toString()));
        QTRY_VERIFY(ui.item("option_Pi"));
        QVERIFY(ui.click("option_Pi"));
        QTRY_COMPARE(ui.view->property("page").toString(), "chat");
        QVERIFY(files->preview().isEmpty());
        QVERIFY(ui.click("session_" + session));
        QVERIFY(desk.current()["draft"].toString().contains("@src/count.ts "));
        QVERIFY(ui.click("filterFiles"));
        QTRY_VERIFY(ui.item("fileFilter"));
        ui.item("fileFilter")->setProperty("text", "count");
        QVERIFY(QDir().mkpath(workspace.filePath("second")));
        QVERIFY(save(workspace.filePath("second/index.txt"), "other"));
        desk.openWorkspace(QUrl::fromLocalFile(workspace.filePath("second")));
        QTRY_VERIFY(ui.item("file_index.txt"));
        QVERIFY(!ui.item("fileFilter"));
        QCOMPARE(ui.warnings.size(), 0);
    }
};

int main(int argc, char **argv) {
    // Set up an isolated home before Qt constructs any GUI or settings objects.
    QTemporaryDir home;
    if (!home.isValid())
        return 1;
    for (auto key : {"HOME", "USERPROFILE", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME",
                     "XDG_RUNTIME_DIR"})
        qputenv(key, QFile::encodeName(home.path()));
    QGuiApplication app(argc, argv);
    QCoreApplication::setOrganizationName("RelayTests");
    QSettings::setDefaultFormat(QSettings::IniFormat);
    QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, home.path());
    setupUi();
    WorkspaceFilesUiTests tests;
    return QTest::qExec(&tests, argc, argv);
}

#include "workspace_files_ui_tests.moc"
