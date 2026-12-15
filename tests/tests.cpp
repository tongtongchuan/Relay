#include "agents/codex/codex.h"
#include "rendering/diff/review.h"
#include "workbenchwindow.h"

#include <QClipboard>
#include <QElapsedTimer>
#include <QFile>
#include <QScreen>
#include <QScopeGuard>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <stdexcept>

static QQuickItem *findItem(QQuickItem *parent, const QString &name) {
    if (parent->objectName() == name && parent->isVisible())
        return parent;
    for (auto *child : parent->childItems()) {
        if (auto *found = findItem(child, name))
            return found;
    }
    return nullptr;
}

static bool click(QQuickWindow *win, const QString &name) {
    // Polish pending QML layouts before mapping item coordinates, even on slow displays.
    QCoreApplication::processEvents();
    const auto frame = win->grabWindow();
    if (qEnvironmentVariableIsSet("RELAY_CAPTURE"))
        frame.save("step-" + QString(name).replace("/", "_") + ".png");
    auto *item = findItem(win->contentItem(), name);
    if (!item || !item->isEnabled())
        return false;
    const auto center = item->mapToScene(item->boundingRect().center()).toPoint();
    if (qEnvironmentVariableIsSet("RELAY_CAPTURE"))
        qInfo() << name << center;
    if (!QRect(QPoint(), win->size()).contains(center))
        return false;
    QTest::mouseClick(win, Qt::LeftButton, Qt::NoModifier, center);
    QCoreApplication::processEvents();
    return true;
}

static QString field(Messages *messages, int row, const QByteArray &name) {
    return messages->index(row).data(messages->roleNames().key(name)).toString();
}

struct ExpectedShortcuts {
    bool multipleTabs = false;
    QString closeAction;
    bool busy = false;
    bool escape = false;
};

static void checkShortcuts(QQuickWindow *win, const ExpectedShortcuts &expected = {}) {
    // A window can be exposed before it receives keyboard focus.
    if (!win->isActive())
        win->requestActivate();
    QTRY_VERIFY(win->isActive());
    auto *root = win->contentItem();
    QTest::keyClick(win, Qt::Key_Slash, Qt::ControlModifier);
    QTRY_VERIFY(findItem(root, "shortcutList"));
    QVERIFY(findItem(root, "shortcut_Ctrl+O"));
    const bool workspace = win->property("hasWorkspace").toBool();
    if (!workspace)
        QCOMPARE(findItem(root, "shortcutList")->property("count").toInt(), 3);
    QCOMPARE(bool(findItem(root, "shortcut_Ctrl+N")), workspace);
    QCOMPARE(bool(findItem(root, "shortcut_Ctrl+K")), workspace);
    QCOMPARE(bool(findItem(root, "shortcut_Ctrl+Tab")), expected.multipleTabs);
    QCOMPARE(bool(findItem(root, "shortcut_Ctrl+Shift+Tab")), expected.multipleTabs);
    auto *close = findItem(root, "shortcut_Ctrl+W");
    QCOMPARE(close ? close->property("text").toString() : QString(), expected.closeAction);
    const auto page = win->property("page").toString();
    const bool chat = workspace && page == "chat";
    const bool send = findItem(root, "shortcut_Enter");
    const bool newline = findItem(root, "shortcut_Shift+Enter");
    const bool escape = findItem(root, "shortcut_Escape");
    auto *command = findItem(root, "shortcut_Ctrl+`");
    const auto commandLabel = command ? command->property("text").toString() : QString();
    QTest::keyClick(win, Qt::Key_Escape);
    QTRY_VERIFY(!findItem(root, "shortcutList"));
    QCOMPARE(send, chat && !expected.busy);
    QCOMPARE(newline, chat && expected.busy);
    QCOMPARE(escape, expected.escape);
    QCOMPARE(!commandLabel.isEmpty(), workspace && page != "command");
    if (!commandLabel.isEmpty())
        QVERIFY(commandLabel == "Open command panel" || commandLabel == "打开命令面板");
}

static const QString patchFixture = R"(--- a/src/count.ts
+++ b/src/count.ts
@@ -8,6 +8,7 @@
   const start = 0;
   const step = 1;
   let count = start;
-  count += 1;
+  count += step;
+  console.log(count);
   return count;
 }
--- /dev/null
+++ b/README.md
@@ -0,0 +1 @@
+# Count
)";

class StreamFixture final : public Agent {
public:
    void start(const Turn &) override {}
    void interrupt() override { emit finished({}, true); }
    void decide(bool) override {}
};

class Tests final : public QObject {
    Q_OBJECT
    QTemporaryDir workspace;
    QString fixture = qEnvironmentVariable("RELAY_FIXTURE");

private slots:
    void initTestCase() {
        QVERIFY(workspace.isValid());
        QVERIFY(QFileInfo::exists(fixture));
        QCoreApplication::setOrganizationName("RelayTests");
        QSettings::setDefaultFormat(QSettings::IniFormat);
        QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, workspace.path());
        setupUi();
    }

    void cleanup() {
        // Let Qt finish stopping this window's animations before the next test opens one.
        QCoreApplication::sendPostedEvents(nullptr, QEvent::MetaCall);
    }

    void diff() {
        const auto files = Review::files(patchFixture);
        QCOMPARE(files.size(), 2);
        const auto first = files.first().toMap();
        QCOMPARE(first["name"].toString(), "count.ts");
        QCOMPARE(first["added"].toInt(), 2);
        QCOMPARE(first["removed"].toInt(), 1);
        const auto lines = first["lines"].toList();
        QCOMPARE(lines.at(4).toMap()["old"].toString(), "11");
        QCOMPARE(lines.at(5).toMap()["number"].toString(), "11");
        const auto patch = Review::files("diff --git a/x y b/x y\r\n--- a/x y\r\n+++ /dev/null\r\n@@ -13 +0,0 @@\r\n--- removed\r\n");
        QCOMPARE(patch.first().toMap()["name"].toString(), "x y");
        QCOMPARE(patch.first().toMap()["removed"].toInt(), 1);
        const auto html = Review::highlight("    const a = '<b>&';");
        QVERIFY(html.contains("    <font"));
        QVERIFY(html.contains("&lt;b&gt;&amp;"));
    }

    void pagination() {
        Store store(":memory:");
        const auto sid = store.openProject(workspace.path(), "Long session");
        for (int i = 0; i < 325; ++i)
            store.addMessage(sid, "user", QString::number(i));
        Messages messages(store);
        messages.select(sid);
        QCOMPARE(messages.rowCount(), 80);
        while (messages.hasEarlier())
            QVERIFY(messages.earlier() > 0);
        QCOMPARE(messages.rowCount(), 325);
        for (int i = 0; i < 325; ++i)
            QCOMPARE(field(&messages, i, "body"), QString::number(i));
    }

    void sessionIsolation() {
        Workbench desk(":memory:");
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        desk.profiles()->save("Codex", fixture);
        const auto original = desk.current()["id"].toLongLong();
        QVERIFY(desk.send("wait"));
        QTRY_COMPARE(desk.messages()->rowCount(), 2);
        desk.addTab("Codex");
        const auto second = desk.current()["id"].toLongLong();
        QVERIFY(desk.send("stream"));
        QTRY_VERIFY(desk.current()["waiting"].toBool());
        QVERIFY(!desk.send("duplicate"));
        desk.select(original);
        QVERIFY(!desk.current()["waiting"].toBool());
        desk.stop();
        QTRY_VERIFY(!desk.current()["busy"].toBool());
        QCOMPARE(field(desk.messages(), 2, "body"), "Generation stopped");
        desk.select(second);
        QVERIFY(desk.current()["waiting"].toBool());
        desk.decide(true);
        QTRY_COMPARE(desk.current()["approval"].toMap()["title"].toString(), "Allow file changes?");
        desk.decide(false);
        QTRY_VERIFY(!desk.anyRunning());
        QCOMPARE(field(desk.messages(), 1, "body"), "答复");
        QCOMPARE(field(desk.messages(), 2, "details"), "passed");
        QCOMPARE(field(desk.messages(), 3, "statusText"), "completed");
        QCOMPARE(field(desk.messages(), 4, "statusText"), "declined");
    }

    void backgroundPatch() {
        SessionDiff changes;
        auto large = [](const QString &path) {
            return QString("--- /dev/null\n+++ b/%1\n@@ -0,0 +1,90000 @@\n").arg(path)
                   + QString("+item\n").repeated(90000);
        };
        changes.set(42, large("old"));
        changes.set(43, patchFixture);
        QVERIFY(!changes.busy());
        QCOMPARE(changes.changes().size(), 2);
        changes.set(44, large("other"));
        changes.set(44, large("latest"));
        QTRY_VERIFY(!changes.busy());
        QCOMPARE(changes.changes().size(), 1);
        QCOMPARE(changes.changes().first().toMap()["name"].toString(), "latest");
        QVERIFY(changes.inspect("old").isEmpty());
        QVERIFY(changes.inspect("latest")["truncated"].toBool());
    }

    void firstProject() {
        const auto db = workspace.filePath("first.sqlite");
        qint64 tab = 0;
        {
            Store store(db);
            QVERIFY(store.projects().isEmpty());
            QVERIFY(store.sessions().isEmpty());
            QCOMPARE(store.initialSession(), 0);
            tab = store.openProject(workspace.path(), "test");
            QVERIFY(tab);
            store.addMessage(tab, "assistant", "partial reply", {}, "running");
        }
        Workbench desk(db);
        QCOMPARE(desk.projects().size(), 1);
        QCOMPARE(desk.workspaces().size(), 1);
        QCOMPARE(desk.current()["id"].toLongLong(), tab);
        QVERIFY(!desk.current()["waiting"].toBool());
        QCOMPARE(field(desk.messages(), 0, "body"), "partial reply");
        QCOMPARE(field(desk.messages(), 0, "statusText"), "interrupted");
    }

    void incompatibleDatabase_data() {
        QTest::addColumn<int>("version");
        QTest::addColumn<QString>("locale");
        QTest::addColumn<QString>("title");
        QTest::addColumn<QString>("reason");
        QTest::addColumn<QString>("backup");
        QTest::addColumn<QString>("move");
        QTest::newRow("unversioned") << 0 << "zh_CN" << "Relay 无法启动" << "版本不兼容" << "备份" << "移到";
        QTest::newRow("version 1") << 1 << "en" << "Relay could not start" << "Incompatible workspace database"
                                 << "back up" << "Move";
        QTest::newRow("version 3") << 3 << "zh_CN" << "Relay 无法启动" << "版本不兼容" << "备份" << "移到";
    }

    void incompatibleDatabase() {
        QFETCH(int, version);
        QFETCH(QString, locale);
        QFETCH(QString, title);
        QFETCH(QString, reason);
        QFETCH(QString, backup);
        QFETCH(QString, move);
        Language language(false, locale);
        const auto path = workspace.filePath(QString("legacy-%1.sqlite").arg(version));
        {
            const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("legacy"); });
            auto db = QSqlDatabase::addDatabase("QSQLITE", "legacy");
            db.setDatabaseName(path);
            QVERIFY(db.open());
            QSqlQuery query(db);
            QVERIFY(query.exec("CREATE TABLE projects (name TEXT)"));
            QVERIFY(query.exec("INSERT INTO projects VALUES ('preserve me')"));
            QVERIFY(query.exec(QString("PRAGMA user_version=%1").arg(version)));
        }
        QFile file(path);
        QVERIFY(file.open(QFile::ReadOnly));
        const auto before = file.readAll();
        QVERIFY(!before.isEmpty());
        file.close();
        QString message;
        try {
            Store store(path);
            QFAIL("Relay opened an incompatible workspace database");
        } catch (const std::runtime_error &error) {
            message = QString::fromUtf8(error.what());
        }
        QVERIFY2(message.contains(reason), qPrintable(message));
        QVERIFY2(message.contains(path), qPrintable(message));
        QVERIFY(message.contains(backup));
        QVERIFY(message.contains(move));
        QVERIFY(file.open(QFile::ReadOnly));
        QCOMPARE(file.readAll(), before);

        QQmlApplicationEngine engine;
        QSignalSpy warnings(&engine, &QQmlEngine::warnings);
        loadStartupError(engine, message);
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().value(0));
        QVERIFY(window);
        QVERIFY(QTest::qWaitForWindowExposed(window));
        QCOMPARE(window->title(), title);
        auto *details = findItem(window->contentItem(), "startupError");
        QVERIFY(details);
        QCOMPARE(details->property("text").toString(), message);
        QVERIFY(click(window, "dismissStartupError"));
        QTRY_VERIFY(!window->isVisible());
        QCOMPARE(warnings.size(), 0);
    }

    void searchAroundMessage() {
        Language language(false, "en");
        const auto db = workspace.filePath("search.sqlite");
        {
            Store seed(db);
            const auto tab = seed.openProject(workspace.path(), "Large session");
            for (int i = 0; i < 420; ++i)
                seed.addMessage(tab, "assistant", i == 181 ? QString("needle 黄色 Ω") : QString::number(i));
        }
        Workbench desk(db);
        QSignalSpy results(&desk, &Workbench::historyReady);
        desk.searchHistory("never-matches");
        desk.searchHistory("NEEDLE 黄色 ω");
        QTRY_COMPARE(results.size(), 1);
        const auto matches = results.takeFirst().first().toList();
        QCOMPARE(matches.size(), 1);
        const auto row = matches.first().toMap();
        QCOMPARE(row["excerpt"].toString(), "needle 黄色 Ω");
        desk.select(row["id"].toLongLong(), row["matchId"].toLongLong());
        auto *messages = desk.messages();
        QCOMPARE(messages->rowCount(), 160);
        QVERIFY(messages->hasEarlier());
        QVERIFY(messages->hasLater());
        QCOMPARE(field(messages, messages->matchRow(), "body"), "needle 黄色 Ω");
        language.setChoice("zh_CN");
        desk.retranslate();
        QCOMPARE(field(messages, messages->matchRow(), "body"), "needle 黄色 Ω");
        while (messages->hasEarlier())
            QVERIFY(messages->earlier() > 0);
        QCOMPARE(messages->matchRow(), 181);
        while (messages->hasLater())
            messages->later();
        QCOMPARE(messages->rowCount(), 420);
        QCOMPARE(field(messages, 419, "body"), "419");
        messages->latest();
        QCOMPARE(messages->rowCount(), 80);
        QCOMPARE(messages->matchRow(), -1);
        for (const auto locale : {"zh_CN", "en"}) {
            language.setChoice(locale);
            desk.searchHistory("黄色");
            QTRY_COMPARE(results.size(), 1);
            const auto hits = results.takeFirst().first().toList();
            QCOMPARE(hits.size(), 1);
            QCOMPARE(hits.first().toMap()["excerpt"].toString(), "needle 黄色 Ω");
        }
    }

    void lockedDatabase() {
        const auto path = workspace.filePath("busy.sqlite");
        Workbench desk(path);
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        const auto first = desk.current()["id"].toLongLong();
        desk.addTab("Pi");
        const auto second = desk.current()["id"].toLongLong();
        desk.select(first);
        QSignalSpy warnings(&desk, &Workbench::notice);
        const auto count = desk.tabs().size();
        {
            auto other = QSqlDatabase::addDatabase("QSQLITE", "lock-holder");
            other.setDatabaseName(path);
            QVERIFY(other.open());
            QSqlQuery lock(other);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            QElapsedTimer blocked;
            blocked.start();
            desk.addTab("Pi");
            QVERIFY(blocked.elapsed() < 1000);
            QCOMPARE(desk.tabs().size(), count);
            QCOMPARE(desk.current()["id"].toLongLong(), first);
            desk.saveDraft("keep me");
            QVERIFY(!desk.send("keep me"));
            QVERIFY(!desk.anyRunning());
            desk.select(second);
            QCOMPARE(desk.current()["id"].toLongLong(), first);
            QCOMPARE(desk.current()["draft"].toString(), "keep me");
            QTRY_VERIFY(warnings.count() > 0);
            QVERIFY(lock.exec("ROLLBACK"));
        }
        QSqlDatabase::removeDatabase("lock-holder");
        desk.select(second);
        QCOMPARE(desk.current()["id"].toLongLong(), second);
        desk.select(first);
        QCOMPARE(desk.current()["draft"].toString(), "keep me");
    }

    void retryStream_data() {
        QTest::addColumn<bool>("firstInsert");
        QTest::newRow("insert locked") << true;
        QTest::newRow("update locked") << false;
    }

    void retryStream() {
        QFETCH(bool, firstInsert);
        const auto path = workspace.filePath(QString("stream-%1.sqlite").arg(firstInsert));
        qint64 id = 0;
        const auto removeLock = qScopeGuard([] { QSqlDatabase::removeDatabase("stream-lock"); });
        {
            Store store(path);
            id = store.openProject(workspace.path(), "test");
            Conversations run(store);
            run.select(id);
            QSignalSpy warnings(&store, &Store::failure);
            QSignalSpy patches(&run, &Conversations::patchChanged);
            auto *agent = new StreamFixture;
            QVERIFY(run.start(agent, {workspace.path(), {}, "hello"}));
            if (!firstInsert)
                emit agent->assistant("a", "before lock", false);

            auto other = QSqlDatabase::addDatabase("QSQLITE", "stream-lock");
            other.setDatabaseName(path);
            QVERIFY(other.open());
            QSqlQuery lock(other);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            emit agent->threadReady("resume-123");
            emit agent->assistant("a", "partial", false);
            emit agent->activity("t", "edit", "edit", "in progress", "running");
            emit agent->activity({}, "info", "unkeyed", {}, "completed");
            emit agent->diff("first patch");
            QTRY_COMPARE(patches.count(), 1);
            emit agent->approval({{"detail", "request"}});
            run.decide(true);
            emit agent->assistant("a", "final reply", true);
            emit agent->activity("t", "edit", "edit", "done", "completed");
            emit agent->diff("last patch");
            emit agent->finished({}, false);
            QCOMPARE(patches.last().at(1).toString(), "last patch");
            QCOMPARE(run.messages()->rowCount(), 5);
            QCOMPARE(field(run.messages(), 1, "body"), "final reply");
            QCOMPARE(field(run.messages(), 2, "details"), "done");
            QCOMPARE(field(run.messages(), 4, "details"), "request");
            QCOMPARE(warnings.size(), 1);
            QVERIFY(run.saving(id));
            run.retranslate();
            QCOMPARE(field(run.messages(), 1, "body"), "final reply");
            run.select(id);
            QCOMPARE(run.messages()->rowCount(), 5);
            QCOMPARE(field(run.messages(), 2, "details"), "done");
            QVERIFY(lock.exec("ROLLBACK"));
            QTRY_COMPARE(store.session(id).value("thread").toString(), "resume-123");
            QTRY_VERIFY(!run.busy(id));
            QCOMPARE(store.patch(id), "last patch");
            QCOMPARE(store.session(id).value("status").toString(), "review");
            QCOMPARE(run.messages()->rowCount(), 5);
        }
        Store reopened(path);
        QCOMPARE(reopened.session(id).value("thread").toString(), "resume-123");
        QCOMPARE(reopened.patch(id), "last patch");
        const auto messages = reopened.history(id, 0, 100);
        QCOMPARE(messages.size(), 5);
        QCOMPARE(messages.at(1).body, "final reply");
        QCOMPARE(messages.at(1).state, "completed");
        QCOMPARE(messages.at(2).details, "done");
        QCOMPARE(messages.at(3).body, "unkeyed");
        QCOMPARE(messages.at(4).details, "request");
    }

    void retryBeforeCompletion() {
        // A read transaction allows BEGIN IMMEDIATE and INSERT but blocks COMMIT.
        const auto path = workspace.filePath("reader.sqlite");
        Store store(path);
        const auto id = store.openProject(workspace.path(), "reader");
        Conversations run(store);
        run.select(id);
        auto *agent = new StreamFixture;
        QVERIFY(run.start(agent, {workspace.path(), {}, "hello"}));
        const auto removeLock = qScopeGuard([] { QSqlDatabase::removeDatabase("reader-lock"); });
        auto reader = QSqlDatabase::addDatabase("QSQLITE", "reader-lock");
        reader.setDatabaseName(path);
        QVERIFY(reader.open());
        QSqlQuery lock(reader);
        QVERIFY(lock.exec("BEGIN"));
        QVERIFY(lock.exec("SELECT id FROM messages"));
        QVERIFY(lock.next());
        emit agent->assistant("a", "start", false);
        emit agent->assistant("b", "second", true);
        QCOMPARE(store.history(id, 0, 10).size(), 1);
        lock.finish();
        QVERIFY(lock.exec("ROLLBACK"));
        QTRY_COMPARE(store.history(id, 0, 10).size(), 3);
        emit agent->assistant("a", " after retry", false);
        emit agent->finished({}, false);
        QVERIFY(!run.busy(id));
        QCOMPARE(field(run.messages(), 1, "body"), "start after retry");
        const auto history = store.history(id, 0, 10);
        QCOMPARE(history.size(), 3);
        QCOMPARE(history.at(1).body, "start after retry");
        QCOMPARE(history.at(2).body, "second");
    }

    void pendingHistory_data() {
        QTest::addColumn<bool>("returnLatest");
        QTest::newRow("jump to latest") << true;
        QTest::newRow("page forward") << false;
    }

    void pendingHistory() {
        QFETCH(bool, returnLatest);
        const auto path = workspace.filePath(QString("pending-%1.sqlite").arg(returnLatest));
        Store store(path);
        const auto id = store.openProject(workspace.path(), "test");
        const auto first = store.addMessage(id, "user", "match").id;
        for (int i = 0; i < 170; ++i)
            store.addMessage(id, "assistant", "older");
        Conversations run(store);
        run.select(id);
        auto *agent = new StreamFixture;
        QVERIFY(run.start(agent, {workspace.path(), {}, "question"}));
        emit agent->assistant("one", "partial", false);
        run.select(id, first);
        auto *messages = run.messages();
        QVERIFY(messages->hasLater());
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("history-lock"); });
        auto other = QSqlDatabase::addDatabase("QSQLITE", "history-lock");
        other.setDatabaseName(path);
        QVERIFY(other.open());
        QSqlQuery lock(other);
        QVERIFY(lock.exec("BEGIN IMMEDIATE"));
        emit agent->assistant("one", "updated", true);
        emit agent->assistant("two", "new reply", true);
        emit agent->finished({}, false);
        QVERIFY(run.saving(id));
        if (returnLatest)
            messages->latest();
        else {
            messages->later();
            QVERIFY(messages->hasLater());
            messages->later();
        }
        QVERIFY(!messages->hasLater());
        const int last = messages->rowCount() - 1;
        QCOMPARE(field(messages, last - 1, "body"), "updated");
        QCOMPARE(field(messages, last, "body"), "new reply");
        run.retranslate();
        QCOMPARE(messages->rowCount(), last + 1);
        if (messages->hasEarlier())
            QVERIFY(messages->earlier() > 0);
        QVERIFY(lock.exec("ROLLBACK"));
        QTRY_VERIFY(!run.busy(id));
        QCOMPARE(field(messages, messages->rowCount() - 2, "body"), "updated");
        QCOMPARE(field(messages, messages->rowCount() - 1, "body"), "new reply");
        QCOMPARE(store.history(id, 0, 500).size(), 174);
    }

    void blockedHistoryRead() {
        const auto path = workspace.filePath("blocked-history.sqlite");
        Store store(path);
        const auto id = store.openProject(workspace.path(), "test");
        qint64 hit = 0;
        for (int i = 0; i < 190; ++i) {
            const auto message = store.addMessage(id, "assistant", QString::number(i));
            if (i == 90)
                hit = message.id;
        }
        Conversations run(store);
        run.select(id);
        auto *agent = new StreamFixture;
        QVERIFY(run.start(agent, {workspace.path(), {}, "question"}));
        emit agent->assistant("one", "partial", false);
        run.select(id, hit);
        auto *messages = run.messages();
        const int count = messages->rowCount();
        QVERIFY(messages->hasEarlier() && messages->hasLater());
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("read-lock"); });
        auto other = QSqlDatabase::addDatabase("QSQLITE", "read-lock");
        other.setDatabaseName(path);
        QVERIFY(other.open());
        QSqlQuery lock(other);
        QVERIFY(lock.exec("BEGIN EXCLUSIVE"));
        emit agent->assistant("one", "final reply", true);
        emit agent->finished({}, false);
        QVERIFY(run.saving(id));
        QCOMPARE(messages->earlier(), 0);
        messages->later();
        QVERIFY(messages->hasEarlier() && messages->hasLater());
        QSignalSpy loaded(messages, &Messages::latestLoaded);
        messages->latest();
        QVERIFY(loaded.isEmpty());
        QCOMPARE(messages->rowCount(), count);
        QCOMPARE(field(messages, messages->matchRow(), "body"), "90");
        QVERIFY(messages->hasEarlier() && messages->hasLater());
        QVERIFY(lock.exec("ROLLBACK"));
        QTRY_VERIFY(!run.busy(id));
        QTRY_VERIFY(!messages->hasLater());
        QCOMPARE(loaded.size(), 1);
        QCOMPARE(field(messages, messages->rowCount() - 1, "body"), "final reply");
        QCOMPARE(store.history(id, 0, 1).last().body, "final reply");
    }

    void blockedJumpKeepsViewport() {
        const auto path = workspace.filePath("jump.sqlite");
        Language language(false, "en");
        Store store(path);
        const auto tab = store.openProject(workspace.path(), "seek");
        const auto hit = store.addMessage(tab, "user", "find me").id;
        for (int i = 0; i < 140; ++i)
            store.addMessage(tab, "user", QString::number(i));
        Workbench desk(path);
        WorkbenchWindow ui;
        auto *window = ui.open(desk, language, {1400, 900});
        QVERIFY(window);
        desk.select(tab, hit);
        auto *view = findItem(window->contentItem(), "conversation");
        QVERIFY(view);
        QTRY_VERIFY(view->property("atYBeginning").toBool() && !view->property("follow").toBool());
        window->grabWindow();
        const auto position = view->property("contentY").toDouble();
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("jump-lock"); });
        auto other = QSqlDatabase::addDatabase("QSQLITE", "jump-lock");
        other.setDatabaseName(path);
        QVERIFY(other.open());
        QSqlQuery lock(other);
        QVERIFY(lock.exec("BEGIN EXCLUSIVE"));
        QVERIFY(click(window, "jumpLatest"));
        QVERIFY(lock.exec("ROLLBACK"));
        window->grabWindow();
        QVERIFY(!view->property("follow").toBool());
        QVERIFY(qAbs(view->property("contentY").toDouble() - position) < 0.5);
        QCOMPARE(desk.messages()->matchRow(), 0);
        QVERIFY(desk.messages()->hasLater());
        QVERIFY(click(window, "jumpLatest"));
        QTRY_VERIFY(view->property("follow").toBool() && view->property("atYEnd").toBool());
        QVERIFY(!desk.messages()->hasLater());
        QCOMPARE(desk.messages()->matchRow(), -1);
    }

    void closeWithIdleDraft() {
        const auto path = workspace.filePath("close-draft.sqlite");
        Language language(false, "en");
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("draft-lock"); });
        qint64 id = 0;
        {
            Workbench desk(path);
            desk.openProject(QUrl::fromLocalFile(workspace.path()));
            id = desk.current().value("id").toLongLong();
            WorkbenchWindow ui;
            auto *window = ui.open(desk, language);
            QVERIFY(window);
            auto other = QSqlDatabase::addDatabase("QSQLITE", "draft-lock");
            other.setDatabaseName(path);
            QVERIFY(other.open());
            QSqlQuery lock(other);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            auto *editor = findItem(window->contentItem(), "editor");
            QVERIFY(editor);
            QVERIFY(editor->setProperty("text", "unsent draft"));
            QVERIFY(!desk.anyRunning());
            QVERIFY(!window->close());
            QVERIFY(window->isVisible());
            QCOMPARE(editor->property("text").toString(), "unsent draft");
            QVERIFY(lock.exec("ROLLBACK"));
            QVERIFY(window->close());
        }
        Store reopened(path);
        QCOMPARE(reopened.session(id).value("draft").toString(), "unsent draft");
    }

    void closeWhileSaving() {
        const auto path = workspace.filePath("close.sqlite");
        Language language(false, "en");
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("quit-lock"); });
        qint64 id = 0;
        {
            Workbench desk(path);
            desk.openProject(QUrl::fromLocalFile(workspace.path()));
            desk.profiles()->save("Codex", fixture);
            id = desk.current().value("id").toLongLong();
            WorkbenchWindow ui;
            auto *window = ui.open(desk, language);
            QVERIFY(window);
            auto other = QSqlDatabase::addDatabase("QSQLITE", "quit-lock");
            other.setDatabaseName(path);
            QVERIFY(other.open());
            QSqlQuery lock(other);
            QVERIFY(desk.send("hello"));
            desk.addTab("Pi");
            QVERIFY(desk.current().value("id").toLongLong() != id);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            QTRY_VERIFY(desk.tabs().first().toMap().value("saving").toBool());
            QVERIFY(!window->close());
            QTRY_VERIFY(findItem(window->contentItem(), "confirm"));
            QVERIFY(click(window, "confirm"));
            QTRY_VERIFY(window->property("quitting").toBool());
            QVERIFY(!window->close());
            QVERIFY(window->isVisible());
            QVERIFY(lock.exec("ROLLBACK"));
            QTRY_VERIFY(!desk.anyRunning());
            QTRY_VERIFY(!window->isVisible());
        }
        Store reopened(path);
        const auto history = reopened.history(id, 0, 10);
        QCOMPARE(history.size(), 2);
        QCOMPARE(history.last().state, "completed");
    }

    void tabHistory() {
        const auto db = workspace.filePath("tabs.sqlite");
        qint64 sid = 0;
        {
            Workbench desk(db);
            desk.openProject(QUrl::fromLocalFile(workspace.path()));
            desk.newWorkspace(desk.current()["project"].toLongLong(), "Pi");
            QCOMPARE(desk.tabs().size(), 1);
            sid = desk.current()["id"].toLongLong();
            desk.saveDraft("pi draft");
            QTest::qWait(475); // The single-shot autosave timer has fired before switching tabs.
            desk.pin(true);
            desk.rename("history project");
            desk.addTab("ACP");
            desk.configure("example", true, "high");
            QCOMPARE(desk.tabs().size(), 2);
            QCOMPARE(desk.tabs().last().toMap()["model"].toString(), "example");
            desk.saveDraft("other");
            const auto acp = desk.current()["id"].toLongLong();
            desk.closeTab(acp);
            QCOMPARE(desk.current()["draft"].toString(), "pi draft");
            desk.select(acp);
            QCOMPARE(desk.current()["draft"].toString(), "other");
            QCOMPARE(desk.current()["effort"].toString(), "");
            desk.profiles()->save("ACP", fixture, "--acp-location");
            desk.configure("", true);
            QVERIFY(desk.send("check-hidden-%_"));
            QTRY_VERIFY(desk.current()["waiting"].toBool());
            desk.closeTab(acp);
            QCOMPARE(desk.tabs().size(), 2);
            desk.decide(false);
            QTRY_VERIFY(!desk.anyRunning());
            desk.closeTab(acp);
            desk.markDone(true);
            desk.archive();
            QVERIFY(desk.current()["id"].toLongLong() != sid);
            QSignalSpy results(&desk, &Workbench::historyReady);
            desk.searchHistory("%_");
            QTRY_COMPARE(results.size(), 1);
            QCOMPARE(results.takeFirst().first().toList().size(), 1);
            desk.searchHistory("CHECK-hidden");
            QTRY_COMPARE(results.size(), 1);
            const auto item = results.takeFirst().first().toList().first().toMap();
            QVERIFY(item["closed"].toBool());
            QVERIFY(item["archived"].toBool());
            desk.select(sid);
            QCOMPARE(desk.current()["status"].toString(), "done");
            QVERIFY(desk.current()["pinned"].toBool());
            QCOMPARE(desk.tabs().size(), 1);
        }
        Workbench desk(db);
        QCOMPARE(desk.current()["id"].toLongLong(), sid);
        QCOMPARE(desk.current()["draft"].toString(), "pi draft");
        QVERIFY(!desk.current()["archived"].toBool());
    }

    void commands() {
        Workbench desk(":memory:");
        QVERIFY(!desk.command());
        Command detached("");
        detached.run("invalid");
        QCOMPARE(detached.state(), "failed");
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        auto *first = desk.command();
        first->run("\"" + fixture + "\" --print \"a b\" ; hello");
        QTRY_COMPARE(first->state(), "exited");
        QCOMPARE(first->exitCode(), 0);
        QCOMPARE(first->output().trimmed(), "a b|;|hello");
        first->run("\"" + fixture + "\" --pause");
        QVERIFY(first->busy());
        QVERIFY(desk.anyRunning());
        desk.newWorkspace(desk.current()["project"].toLongLong(), "Codex");
        QVERIFY(first != desk.command());
        desk.stopAll();
        QTRY_COMPARE(first->state(), "stopped");
        first->clear();
        QCOMPARE(first->state(), "idle");
        QVERIFY(!desk.anyRunning());
    }

    void archiveLastWorkspace() {
        Workbench desk(":memory:");
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        desk.rename("Alpha");
        const auto local = desk.current()["id"].toLongLong();
        QSignalSpy results(&desk, &Workbench::historyReady);
        desk.searchHistory("");
        QCOMPARE(results.takeFirst().first().toList().size(), 1);
        desk.archive();
        QCOMPARE(desk.workspaces().size(), 1);
        QVERIFY(desk.current()["id"].toLongLong() != local);
        desk.searchHistory("Alpha");
        const auto archived = results.takeFirst().first().toList();
        QCOMPARE(archived.size(), 1);
        QVERIFY(archived.first().toMap()["archived"].toBool());
        desk.select(local);
        QCOMPARE(desk.current()["title"].toString(), "Alpha");
    }

    void approvalWithLocation_data() {
        QTest::addColumn<QString>("input");
        QTest::newRow("missing raw input") << QString("missing");
        QTest::newRow("blank raw input") << QString("blank");
    }

    void approvalWithLocation() {
        QFETCH(QString, input);
        Language language(false, "en");
        const auto path = workspace.filePath("acp-location-" + input + ".sqlite");
        Workbench desk(path);
        WorkbenchWindow ui;
        auto *window = ui.open(desk, language);
        QVERIFY(window);
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        desk.addTab("ACP");
        desk.configure("", true);
        desk.profiles()->save("ACP", fixture, "--acp-location");
        QVERIFY(desk.send(input));
        QTRY_VERIFY(desk.current()["waiting"].toBool());
        const auto expected = QString(300, u'x') + " final instruction\nsrc/示例.txt";
        auto *body = findItem(window->contentItem(), "approvalDetails");
        QVERIFY(body);
        QCOMPARE(body->property("text").toString(), expected);
        QVERIFY(click(window, "copyApproval"));
        QCOMPARE(QGuiApplication::clipboard()->text(), expected);
        QVERIFY(click(window, "decline"));
        QTRY_VERIFY(!desk.anyRunning());
        const auto id = desk.current()["id"].toLongLong();
        Store check(path);
        const auto saved = check.history(id, 0, 2);
        QCOMPARE(saved.size(), 2);
        QCOMPARE(saved.last().state, "declined");
        QCOMPARE(saved.last().details, expected);
    }

    void replacedConfirmation_data() {
        QTest::addColumn<QString>("agent");
        QTest::addColumn<QString>("button");
        for (const auto &agent : {QString("Pi"), QString("Codex")}) {
            QTest::newRow(qPrintable(agent + " approve")) << agent << QString("approve");
            QTest::newRow(qPrintable(agent + " decline")) << agent << QString("decline");
        }
    }

    void replacedConfirmation() {
        QFETCH(QString, agent);
        QFETCH(QString, button);
        Language language(false, "en");
        Workbench desk(":memory:");
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        if (agent == "Pi") {
            desk.addTab(agent);
            desk.configure("", true);
        }
        desk.profiles()->save(agent, fixture);
        WorkbenchWindow ui;
        auto *window = ui.open(desk, language, {1400, 900});
        QVERIFY(window);
        QVERIFY(desk.send(button));
        const auto detail = [&] { return desk.current()["approval"].toMap()["detail"].toString(); };
        QTRY_COMPARE(detail(), "Same action");
        window->grabWindow();
        auto *action = findItem(window->contentItem(), button);
        QVERIFY(action);
        const auto point = action->mapToScene(action->boundingRect().center()).toPoint();
        QTest::mousePress(window, Qt::LeftButton, Qt::NoModifier, point);
        QVERIFY(action->property("down").toBool());
        const auto pressed = desk.current()["approvalRevision"];
        QTRY_VERIFY(desk.current()["approvalRevision"] != pressed);
        QCOMPARE(detail(), "Same action");
        QTest::mouseRelease(window, Qt::LeftButton, Qt::NoModifier, point);
        QVERIFY(desk.current()["waiting"].toBool());
        QVERIFY(click(window, button));
        QTRY_VERIFY(!desk.anyRunning());
        QCOMPARE(desk.messages()->rowCount(), 2);
        QCOMPARE(field(desk.messages(), 1, "statusText"), button == "approve" ? "completed" : "declined");
    }

    void profileAndRestore() {
        const auto db = workspace.filePath("test.sqlite");
        const auto local = QUrl::fromLocalFile(workspace.path());
        for (auto prompt : {"stream", "resume"}) {
            Workbench desk(db);
            if (QString(prompt) == "stream") {
                desk.openProject(local);
                desk.openProject(local);
                QCOMPARE(desk.projects().size(), 1);
                desk.profiles()->save("Codex", fixture);
                desk.rename("本地项目");
            } else {
                QCOMPARE(desk.profiles()->get("Codex")["program"].toString(), QDir::toNativeSeparators(fixture));
                QCOMPARE(desk.current()["title"].toString(), "本地项目");
                QCOMPARE(desk.current()["draft"].toString(), "draft");
                QCOMPARE(desk.changes().size(), 1);
                QCOMPARE(desk.messages()->rowCount(), 5);
                desk.configure("", true);
            }
            const int start = desk.messages()->rowCount();
            QVERIFY(desk.send(prompt));
            QTRY_VERIFY(desk.current()["waiting"].toBool());
            QCOMPARE(desk.current()["approval"].toMap()["detail"].toString(), "fixture test");
            desk.decide(true);
            QTRY_COMPARE(desk.current()["approval"].toMap()["title"].toString(), "Allow file changes?");
            desk.decide(false);
            QTRY_VERIFY(!desk.current()["busy"].toBool());
            QCOMPARE(desk.messages()->rowCount(), start + 5);
            QCOMPARE(field(desk.messages(), start + 1, "body"), "答复");
            QCOMPARE(field(desk.messages(), start + 2, "details"), "passed");
            QCOMPARE(field(desk.messages(), start + 4, "statusText"), "declined");
            QCOMPARE(desk.changes().first().toMap()["name"].toString(), "test");
            desk.saveDraft("draft");
        }
    }

    void stdio() {
        Codex agent(fixture);
        QSignalSpy answers(&agent, &Agent::assistant);
        QSignalSpy approvals(&agent, &Agent::approval);
        QSignalSpy done(&agent, &Agent::finished);
        agent.start({workspace.path(), {}, "stream"});
        QTRY_COMPARE(approvals.size(), 1);
        QCOMPARE(answers.size(), 3);
        QCOMPARE(answers.at(0).at(1).toString(), "答");
        QCOMPARE(answers.at(1).at(1).toString(), "复");
        QVERIFY(answers.at(2).at(2).toBool());
        agent.decide(true);
        QTRY_COMPARE(approvals.size(), 2);
        agent.decide(false);
        QTRY_COMPARE(done.size(), 1);
        QVERIFY(done.first().first().toString().isEmpty());
    }

    void interruptAndErrors() {
        Codex agent(fixture);
        QSignalSpy activity(&agent, &Agent::activity);
        QSignalSpy done(&agent, &Agent::finished);
        agent.start({workspace.path(), {}, "wait"});
        QTRY_COMPARE(activity.size(), 1);
        agent.interrupt();
        QTRY_COMPARE(done.size(), 1);
        QVERIFY(done.first().last().toBool());
        for (auto scenario : {"invalid", "invalid-json", "missing"}) {
            const QString mode(scenario);
            Codex failed(mode == "missing" ? workspace.filePath("missing") : fixture);
            QSignalSpy errors(&failed, &Agent::finished);
            failed.start({workspace.path(), {}, scenario, mode});
            QTRY_COMPARE(errors.size(), 1);
            const auto message = errors.first().first().toString();
            QVERIFY2(message.contains(mode == "invalid" ? "model unavailable" :
                                      mode == "missing" ? "Could not start" : "JSONL"), qPrintable(message));
        }
    }


    void layoutPreferences() {
        QSettings().remove("layout");
        QQuickWindow original;
        original.resize(935, 670);
        original.setProperty("sideWidth", 318);
        original.setProperty("reviewWidth", 396);
        original.setProperty("groupByProject", true);
        original.setProperty("sideOpen", true);
        original.setProperty("reviewOpen", false);
        saveLayout(original);
        // A temporary overlay in a narrow window must not replace either desktop choice.
        original.setProperty("narrow", true);
        original.setProperty("compact", true);
        original.setProperty("sideOpen", false);
        original.setProperty("reviewOpen", true);
        saveLayout(original);
        QQuickWindow restored;
        restoreLayout(restored);
        QCOMPARE(restored.size(), original.size().boundedTo(restored.screen()->availableSize()));
        QCOMPARE(restored.property("sideWidth").toInt(), 318);
        QCOMPARE(restored.property("reviewWidth").toInt(), 396);
        QVERIFY(restored.property("groupByProject").toBool());
        QVERIFY(restored.property("sideOpen").toBool());
        QVERIFY(!restored.property("reviewOpen").toBool());
        QSettings().remove("layout");
    }

    void languageChoice() {
        QSettings().remove("ui/language");
        {
            Language language(true, "zh_CN");
            QCOMPARE(language.locale(), "zh_CN");
            language.setChoice("en");
            QCOMPARE(language.locale(), "en");
            QCOMPARE(Workbench::tr("now"), "now");
            language.setChoice("unknown");
            QCOMPARE(language.choice(), "en");
        }
        {
            Language language(true);
            QCOMPARE(language.choice(), "en");
            QCOMPARE(language.locale(), "en");
            language.setChoice("zh_CN");
            QCOMPARE(Workbench::tr("now"), "刚刚");
        }
        {
            Language language(false, "en");
            QCOMPARE(language.locale(), "en");
            language.setChoice("system");
            QVERIFY(language.locale() == "zh_CN" || language.locale() == "en");
        }
        QCOMPARE(QSettings().value("ui/language").toString(), "zh_CN");
        QSettings().remove("ui/language");
    }

    void streamingSearch() {
        const QString body = "needle " + QString(33000, u'B');
        const auto path = workspace.filePath("running-search.sqlite");
        Language language(false, "en");
        Workbench desk(path);
        Store seed(path);
        const auto tab = seed.openProject(workspace.path(), "Streaming");
        auto row = seed.addMessage(tab, "assistant", body, {}, "running");
        desk.select(tab);
        WorkbenchWindow ui;
        auto *window = ui.open(desk, language);
        QVERIFY(window);
        auto *root = window->contentItem();
        QTRY_VERIFY(findItem(root, "messagePages"));
        QCOMPARE(findItem(root, "messagePages")->property("page").toInt(), 2);
        QSignalSpy results(&desk, &Workbench::historyReady);
        desk.searchHistory("needle");
        QTRY_COMPARE(results.size(), 1);
        const auto hit = results.takeFirst().first().toList().first().toMap();
        QCOMPARE(hit["matchOffset"].toInt(), 0);
        desk.select(tab, hit["matchId"].toLongLong(), hit["matchOffset"].toInt());
        QTRY_VERIFY(findItem(root, "messagePages"));
        auto *output = findItem(root, "messagePages");
        QCOMPARE(output->property("page").toInt(), 0);
        QVERIFY(output->property("pageText").toString().startsWith("needle"));
        row.body += QString(17000, u'C');
        desk.messages()->change(row);
        QCOMPARE(output->property("page").toInt(), 0);
        row.state = "completed";
        desk.messages()->change(row);
        QCOMPARE(output->property("page").toInt(), 0);
    }

    void longMessage() {
        // The emoji crosses the first UTF-16 page boundary.
        const auto body = QString(16383, u'a') + QStringLiteral("🦋") + QString(198000, u'汉') + " needle";
        const auto db = workspace.filePath("long.sqlite");
        qint64 tab = 0;
        {
            Store seed(db);
            tab = seed.openProject(workspace.path(), "Large text");
            seed.addMessage(tab, "terminal", "build", body, "completed");
            seed.addMessage(tab, "assistant", body, {}, "completed");
        }
        Language language(false, "zh_CN");
        Workbench desk(db);
        desk.select(tab);
        WorkbenchWindow ui;
        auto *window = ui.open(desk, language, {1400, 900});
        QVERIFY(window);
        auto *root = window->contentItem();
        QTRY_VERIFY(findItem(root, "messagePages"));
        auto *output = findItem(root, "messagePages");
        QCOMPARE(output->property("page").toInt(), 0);
        QCOMPARE(output->property("pageText").toString().size(), 16383);
        QVERIFY(click(window, "messagePagesNext"));
        QCOMPARE(output->property("page").toInt(), 1);
        QVERIFY(output->property("pageText").toString().startsWith(QStringLiteral("🦋")));
        QVERIFY(click(window, "messagePagesCopy"));
        QCOMPARE(QGuiApplication::clipboard()->text(), body);
        QVERIFY(click(window, "tool_terminal"));
        QTRY_VERIFY(findItem(root, "toolPages"));
        QVERIFY(click(window, "toolPagesNext"));
        QVERIFY(click(window, "toolPagesCopy"));
        QCOMPARE(QGuiApplication::clipboard()->text(), "build\n\n" + body);

        QSignalSpy results(&desk, &Workbench::historyReady);
        for (const QString term : {"needle", "🦋"}) {
            desk.searchHistory(term);
            QTRY_COMPARE(results.size(), 1);
            const auto hit = results.takeFirst().first().toList().first().toMap();
            QCOMPARE(hit["matchOffset"].toInt(), body.indexOf(term));
            desk.select(tab, hit["matchId"].toLongLong(), hit["matchOffset"].toInt());
            QTRY_VERIFY(findItem(root, "messagePages"));
            output = findItem(root, "messagePages");
            const int page = term == "🦋" ? 1 : output->property("count").toInt() - 1;
            QCOMPARE(output->property("page").toInt(), page);
            QVERIFY(output->property("pageText").toString().contains(term));
        }
        QCOMPARE(ui.warnings.size(), 0);
    }

    void welcome() {
        Language language(false, "en");
        Workbench desk(":memory:");
        QVERIFY(desk.current().isEmpty());
        QVERIFY(desk.workspaces().isEmpty());
        QVERIFY(!desk.send("hello"));
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language);
        QVERIFY(win);
        auto *root = win->contentItem();
        QVERIFY(!findItem(root, "editor"));
        QVERIFY(findItem(root, "openProject"));
        QCOMPARE(findItem(root, "openProject")->property("text").toString(), "Open project");
        checkShortcuts(win);
        QVERIFY(click(win, "settings"));
        QVERIFY(click(win, "language_zh_CN"));
        QVERIFY(click(win, "saveSettings"));
        QTRY_COMPARE(findItem(root, "openProject")->property("text").toString(), "打开项目");
        QVERIFY(click(win, "openProject"));
        auto *folder = win->findChild<QObject *>("folderPicker");
        QVERIFY(folder);
        QTRY_VERIFY(folder->property("visible").toBool());
        QMetaObject::invokeMethod(folder, "reject");
        QTRY_VERIFY(!folder->property("visible").toBool());
        QVERIFY(desk.projects().isEmpty());
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        QTRY_VERIFY(findItem(root, "editor"));
        QCOMPARE(desk.current()["title"].toString(), "新工作区");
        QCOMPARE(desk.messages()->rowCount(), 0);
        language.setChoice("en");
        QCOMPARE(desk.current()["title"].toString(), "New workspace");
        QCOMPARE(ui.warnings.size(), 0);
    }

    void shortcutsDuringGeneration() {
        Language language(false, "en");
        Workbench desk(":memory:");
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        desk.profiles()->save("Codex", fixture);
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {1400, 900});
        QVERIFY(win);
        QVERIFY(desk.send("wait"));
        QTRY_COMPARE(desk.messages()->rowCount(), 2);
        QVERIFY(!desk.current()["waiting"].toBool());
        checkShortcuts(win, {.busy = true, .escape = true});
        auto *submit = findItem(win->contentItem(), "submit");
        QVERIFY(submit && submit->isEnabled());
        QVERIFY(click(win, "editor"));
        QTest::keyClick(win, Qt::Key_A);
        QTest::keyClick(win, Qt::Key_Return);
        QCOMPARE(desk.current()["draft"].toString(), "a");
        QTest::keyClick(win, Qt::Key_Return, Qt::ShiftModifier);
        QCOMPARE(desk.current()["draft"].toString(), "a\n");
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!desk.anyRunning());
        checkShortcuts(win);
        QTest::keyClick(win, Qt::Key_QuoteLeft, Qt::ControlModifier);
        QTRY_VERIFY(findItem(win->contentItem(), "commandLine"));
        checkShortcuts(win, {.closeAction = "Close command panel", .escape = true});
        auto *openCommand = findItem(win->contentItem(), "runCommand");
        QVERIFY(openCommand && !openCommand->isEnabled());
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QTRY_COMPARE(win->property("page").toString(), "chat");
        QVERIFY(openCommand->isEnabled());
        QTest::keyClick(win, Qt::Key_T, Qt::ControlModifier);
        QTRY_COMPARE(desk.tabs().size(), 2);
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QTRY_COMPARE(desk.tabs().size(), 1);
        QCOMPARE(ui.warnings.size(), 0);
    }

    void shortcutsWhileSaving() {
        const auto path = workspace.filePath("shortcuts.sqlite");
        Language language(false, "en");
        Workbench desk(path);
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        desk.profiles()->save("Codex", fixture);
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {800, 600});
        QVERIFY(win);
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("shortcut-lock"); });
        auto other = QSqlDatabase::addDatabase("QSQLITE", "shortcut-lock");
        other.setDatabaseName(path);
        QVERIFY(other.open());
        QSqlQuery lock(other);
        QVERIFY(desk.send("hello"));
        QVERIFY(lock.exec("BEGIN IMMEDIATE"));
        QTRY_VERIFY(desk.current()["saving"].toBool());
        QVERIFY(desk.current()["busy"].toBool());
        QVERIFY(desk.current()["stopping"].toBool());
        auto *submit = findItem(win->contentItem(), "submit");
        QVERIFY(submit && !submit->isEnabled());
        checkShortcuts(win, {.busy = true});

        // Escape can still dismiss an overlay or panel while the save is pending.
        QTest::keyClick(win, Qt::Key_B, Qt::ControlModifier);
        QTRY_VERIFY(win->property("overlayOpen").toBool());
        checkShortcuts(win, {.busy = true, .escape = true});
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!win->property("overlayOpen").toBool());
        QTest::keyClick(win, Qt::Key_QuoteLeft, Qt::ControlModifier);
        QTRY_COMPARE(win->property("page").toString(), "command");
        checkShortcuts(win, {.closeAction = "Close command panel", .busy = true, .escape = true});
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_COMPARE(win->property("page").toString(), "chat");
        QVERIFY(desk.current()["saving"].toBool());
        checkShortcuts(win, {.busy = true});

        QVERIFY(lock.exec("ROLLBACK"));
        QTRY_VERIFY(!desk.anyRunning());
        checkShortcuts(win);
        QCOMPARE(field(desk.messages(), 1, "body"), "Hello!");
        QCOMPARE(ui.warnings.size(), 0);
    }

    void languageDuringStream() {
        Language language(false, "zh_CN");
        Workbench desk(":memory:");
        desk.openProject(QUrl::fromLocalFile(workspace.path()));
        desk.profiles()->save("Codex", fixture);
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {1400, 900});
        QVERIFY(win);
        QVERIFY(desk.send("switch-language"));
        QTRY_VERIFY(desk.current()["waiting"].toBool());
        checkShortcuts(win, {.busy = true, .escape = true});
        QCOMPARE(field(desk.messages(), 1, "body"), "答");
        QCOMPARE(field(desk.messages(), 1, "statusText"), "running");
        QVERIFY(click(win, "settings"));
        QVERIFY(click(win, "language_en"));
        QTRY_COMPARE(language.locale(), "en");
        QCOMPARE(field(desk.messages(), 1, "body"), "答");
        QCOMPARE(field(desk.messages(), 1, "statusText"), "running");
        QVERIFY(click(win, "saveSettings"));
        QVERIFY(click(win, "decline"));
        QTRY_VERIFY(!desk.anyRunning());
        QCOMPARE(field(desk.messages(), 1, "body"), "答复");
        QCOMPARE(field(desk.messages(), 1, "statusText"), "completed");
        QCOMPARE(ui.warnings.size(), 0);
    }

    void interface() {
        Language language(false, "zh_CN");
        const auto db = workspace.filePath("interface.sqlite");
        {
            Store seed(db);
            const auto id = seed.openProject(workspace.path(), "test");
            TurnChanges changes;
            changes.patch = patchFixture;
            QVERIFY(seed.saveTurn(id, changes, false));
            seed.addMessage(id, "user", "Review issue 300");
            seed.addMessage(id, "terminal", "test", "passed", "completed");
        }
        Workbench desk(db);
        desk.profiles()->save("Codex", fixture);
        desk.profiles()->save("Pi", fixture);
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {1400, 900});
        QVERIFY(win);
        QTest::qWait(80);
        auto *root = win->contentItem();
        auto *review = findItem(root, "reviewPane");
        auto *content = findItem(root, "messageContent");
        QVERIFY(content && review);
        QCOMPARE(review->mapToScene(QPointF()).x(), 1400.0 - review->width());
        QCOMPARE(findItem(root, "sidebar")->width(), 272.0);
        QCOMPARE(win->grabWindow().size(), win->size() * win->devicePixelRatio());
        QCOMPARE(content->mapToScene(QPointF()).x(), 300.0);
        checkShortcuts(win);
        QSignalSpy notices(&desk, &Workbench::notice);
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QCOMPARE(notices.size(), 0);
        QTest::keyClick(win, Qt::Key_L, Qt::ControlModifier);
        QTRY_VERIFY(findItem(root, "editor") && findItem(root, "editor")->hasActiveFocus());
        QVERIFY(click(win, "file_src/count.ts"));
        QTRY_COMPARE(win->property("previewPath").toString(), "src/count.ts");
        QTRY_VERIFY(findItem(root, "inspectorLines"));
        QTRY_VERIFY(findItem(root, "inspectorLines")->property("count").toInt() > 8);
        QTRY_VERIFY(findItem(root, "codeRow1") && findItem(root, "sourceLine1"));
        auto *codeRow = findItem(root, "codeRow1");
        auto *sourceLine = findItem(root, "sourceLine1");
        QVERIFY(codeRow->height() <= 26);
        QCOMPARE(sourceLine->property("textFormat").toInt(), int(Qt::RichText));
        QVERIFY(sourceLine->property("text").toString().contains("  <font"));
        QVERIFY(click(win, "raw"));
        QTRY_VERIFY(!findItem(root, "inspectorLines"));
        checkShortcuts(win, {.closeAction = "关闭预览", .escape = true});
        QVERIFY(click(win, "closePreview"));
        QCOMPARE(win->property("page").toString(), "chat");
        QVERIFY(click(win, "file_src/count.ts"));
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QTRY_COMPARE(win->property("page").toString(), "chat");
        QCOMPARE(win->property("previewPath").toString(), QString());
        QVERIFY(click(win, "file_src/count.ts"));
        QVERIFY(click(win, "referenceFile"));
        QTRY_VERIFY(findItem(root, "editor") && findItem(root, "editor")->hasActiveFocus());
        QCOMPARE(desk.current()["draft"].toString(), "@src/count.ts ");
        findItem(root, "editor")->setProperty("text", "");
        QVERIFY(click(win, "tool_terminal"));
        QVERIFY(click(win, "tool_terminal"));
        QVERIFY(desk.send("stream"));
        QTRY_VERIFY(desk.current()["waiting"].toBool());
        QTRY_VERIFY(findItem(root, "approvalCard"));
        QVERIFY(click(win, "editor"));
        QTest::keyClick(win, Qt::Key_Slash);
        QTRY_VERIFY(findItem(root, "completion"));
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!findItem(root, "completion"));
        QVERIFY(desk.current()["waiting"].toBool());
        QVERIFY(click(win, "settings"));
        QTRY_VERIFY(findItem(root, "codexPath"));
        // The approval can arrive before the next batch of streamed text is published.
        QTRY_COMPARE(field(desk.messages(), 3, "body"), "答复");
        QVERIFY(click(win, "language_en"));
        QTRY_COMPARE(language.locale(), "en");
        QCOMPARE(desk.current()["title"].toString(), "stream");
        QCOMPARE(desk.current()["draft"].toString(), "/");
        QTRY_COMPARE(desk.current()["approval"].toMap()["title"].toString(), "Allow command?");
        QCOMPARE(field(desk.messages(), 0, "body"), "Review issue 300");
        QCOMPARE(field(desk.messages(), 3, "body"), "答复");
        QVERIFY(click(win, "language_zh_CN"));
        QTRY_COMPARE(desk.current()["approval"].toMap()["title"].toString(), "请求运行命令");
        QCOMPARE(desk.current()["title"].toString(), "stream");
        QVERIFY(click(win, "profile_ACP"));
        QTRY_VERIFY(findItem(root, "acpArguments"));
        QVERIFY(click(win, "saveSettings"));
        QTRY_VERIFY(!findItem(root, "acpArguments"));
        QVERIFY(click(win, "approve"));
        QTRY_COMPARE(desk.current()["approval"].toMap()["title"].toString(), "请求修改文件");
        QVERIFY(click(win, "decline"));
        QVERIFY(!desk.current()["waiting"].toBool());
        QTRY_VERIFY(!desk.current()["busy"].toBool());
        QVERIFY(click(win, "newSession"));
        QTRY_VERIFY(findItem(root, "option_Pi"));
        QVERIFY(click(win, "option_Pi"));
        QTRY_COMPARE(desk.messages()->rowCount(), 0);
        QCOMPARE(desk.current()["agent"].toString(), "Pi");
        checkShortcuts(win, {.multipleTabs = true, .closeAction = "关闭标签"});
        QTest::keyClick(win, Qt::Key_Tab, Qt::ControlModifier);
        QTRY_COMPARE(desk.current()["agent"].toString(), "Codex");
        QTest::keyClick(win, Qt::Key_Tab, Qt::ControlModifier | Qt::ShiftModifier);
        QTRY_COMPARE(desk.current()["agent"].toString(), "Pi");
        desk.configure("", true);
        QVERIFY(click(win, "editor"));
        QTest::keyClick(win, Qt::Key_Slash);
        QTRY_VERIFY(findItem(root, "suggestion_0"));
        QVERIFY(click(win, "suggestion_0"));
        QTRY_VERIFY(findItem(root, "workspaceName"));
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!findItem(root, "workspaceName"));
        QVERIFY(click(win, "editor"));
        QTest::keyClick(win, Qt::Key_A);
        QTest::keyClick(win, Qt::Key_Return, Qt::ShiftModifier);
        QTest::keyClick(win, Qt::Key_B);
        QTRY_COMPARE(desk.current()["draft"].toString(), "a\nb");
        QTest::keyClick(win, Qt::Key_Return);
        QTRY_VERIFY(desk.current()["busy"].toBool());
        QCOMPARE(field(desk.messages(), 0, "body"), "a\nb");
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!desk.current()["busy"].toBool());
        QTest::keyClick(win, Qt::Key_K, Qt::ControlModifier);
        QTRY_VERIFY(findItem(root, "search") && findItem(root, "search")->hasActiveFocus());
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!findItem(root, "search"));
        QTest::keyClick(win, Qt::Key_K, Qt::ControlModifier);
        QTRY_VERIFY(findItem(root, "search") && findItem(root, "search")->hasActiveFocus());
        for (const auto key : {Qt::Key_3, Qt::Key_0, Qt::Key_0})
            QTest::keyClick(win, key);
        QTest::keyClick(win, Qt::Key_Return);
        QTRY_VERIFY(desk.messages()->matchRow() >= 0);
        QVERIFY(field(desk.messages(), desk.messages()->matchRow(), "body").contains("300"));
        QTRY_VERIFY(!findItem(root, "search"));
        QVERIFY(click(win, "newWorkspace"));
        QTRY_VERIFY(findItem(root, "workspaceName"));
        QVERIFY(click(win, "createWorkspace"));
        QTRY_COMPARE(desk.tabs().size(), 1);
        QTRY_VERIFY(!desk.repository()->busy());
        QVERIFY(click(win, "newSession"));
        QTRY_VERIFY(findItem(root, "option_ACP"));
        QVERIFY(click(win, "option_ACP"));
        QTRY_COMPARE(desk.current()["agent"].toString(), "ACP");
        QVERIFY(!desk.send("test"));
        QVERIFY(click(win, "permission"));
        QTRY_VERIFY(findItem(root, "option_write"));
        QVERIFY(click(win, "option_write"));
        QTRY_VERIFY(findItem(root, "confirm"));
        QVERIFY(click(win, "confirm"));
        QVERIFY(desk.current()["writable"].toBool());
        QVERIFY(click(win, "runCommand"));
        QTRY_VERIFY(findItem(root, "commandLine"));
        checkShortcuts(win, {.multipleTabs = true, .closeAction = "关闭命令面板", .escape = true});
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QTRY_VERIFY(!findItem(root, "commandLine"));
        win->resize(800, 600);
        QTRY_VERIFY(!findItem(root, "sidebar"));
        QVERIFY(!findItem(root, "reviewPane"));
        QVERIFY(click(win, "toggleReview"));
        QTRY_VERIFY(findItem(root, "reviewPane"));
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!findItem(root, "reviewPane"));
        QCOMPARE(ui.warnings.size(), 0);
    }
};

QTEST_MAIN(Tests)
#include "tests.moc"
