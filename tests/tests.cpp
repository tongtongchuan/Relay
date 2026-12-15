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

static bool visibleInList(QQuickItem *list, const QString &name) {
    auto *item = findItem(list, name);
    return item && list->boundingRect().contains(item->mapToItem(list, item->boundingRect().center()));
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
    bool multipleSessions = false;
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
    QCOMPARE(bool(findItem(root, "shortcut_F5")), workspace);
    QVERIFY(!findItem(root, "shortcut_Ctrl+`"));
    QCOMPARE(bool(findItem(root, "shortcut_Ctrl+Tab")), expected.multipleSessions);
    QCOMPARE(bool(findItem(root, "shortcut_Ctrl+Shift+Tab")), expected.multipleSessions);
    auto *close = findItem(root, "shortcut_Ctrl+W");
    QCOMPARE(close ? close->property("text").toString() : QString(), expected.closeAction);
    const bool chat = workspace && win->property("page").toString() == "chat";
    const bool send = findItem(root, "shortcut_Enter");
    const bool newline = findItem(root, "shortcut_Shift+Enter");
    const bool escape = findItem(root, "shortcut_Escape");
    QTest::keyClick(win, Qt::Key_Escape);
    QTRY_VERIFY(!findItem(root, "shortcutList"));
    QCOMPARE(send, chat && !expected.busy);
    QCOMPARE(newline, chat && expected.busy);
    QCOMPARE(escape, expected.escape);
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
        const auto sid = store.openWorkspace(workspace.path()).value("id").toLongLong();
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
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        desk.profiles()->save("Codex", fixture);
        const auto original = desk.current()["id"].toLongLong();
        QVERIFY(desk.send("wait"));
        QTRY_COMPARE(desk.messages()->rowCount(), 2);
        desk.newSession(desk.current()["workspace"].toLongLong(), "Codex");
        const auto second = desk.current()["id"].toLongLong();
        QVERIFY(desk.send("stream"));
        QTRY_VERIFY(desk.current()["waiting"].toBool());
        QVERIFY(!desk.send("duplicate"));
        desk.select(original);
        QCOMPARE(desk.current()["title"].toString(), "wait");
        QCOMPARE(desk.workspaces().size(), 1);
        QVERIFY(desk.workspaces().first().toMap()["waiting"].toBool());
        QVERIFY(!desk.current()["waiting"].toBool());
        desk.stop();
        QTRY_VERIFY(!desk.current()["busy"].toBool());
        QCOMPARE(field(desk.messages(), 2, "body"), "Generation stopped");
        desk.select(second);
        QCOMPARE(desk.current()["title"].toString(), "stream");
        QVERIFY(desk.current()["waiting"].toBool());
        desk.decide(true);
        QTRY_COMPARE(desk.current()["approval"].toMap()["title"].toString(), "Allow file changes?");
        desk.decide(false);
        QTRY_VERIFY(!desk.anyRunning());
        QCOMPARE(field(desk.messages(), 1, "body"), "答复");
        QCOMPARE(field(desk.messages(), 2, "details"), "passed");
        QCOMPARE(field(desk.messages(), 3, "statusText"), "completed");
        QCOMPARE(field(desk.messages(), 4, "statusText"), "declined");
        QCOMPARE(desk.current()["status"].toString(), "review");
        desk.select(original);
        QCOMPARE(desk.current()["status"].toString(), "open");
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

    void firstWorkspace() {
        const auto db = workspace.filePath("first.sqlite");
        qint64 session = 0;
        {
            Store store(db);
            QVERIFY(store.openSessions().isEmpty());
            QCOMPARE(store.initialSession(), 0);
            session = store.openWorkspace(workspace.path()).value("id").toLongLong();
            QVERIFY(session);
            store.addMessage(session, "assistant", "partial reply", {}, "running");
        }
        Workbench desk(db);
        QCOMPARE(desk.currentSessions().size(), 1);
        QCOMPARE(desk.workspaces().size(), 1);
        QCOMPARE(desk.current()["id"].toLongLong(), session);
        QVERIFY(!desk.current()["waiting"].toBool());
        QCOMPARE(field(desk.messages(), 0, "body"), "partial reply");
        QCOMPARE(field(desk.messages(), 0, "statusText"), "interrupted");
    }

    void folderIdentity() {
        const auto path = workspace.filePath("folders.sqlite");
        const auto first = workspace.filePath("one/demo");
        const auto second = workspace.filePath("two/demo");
        QVERIFY(QDir().mkpath(first));
        QVERIFY(QDir().mkpath(second));
        qint64 folder = 0, session = 0;
        {
            Workbench desk(path);
            desk.openWorkspace(QUrl::fromLocalFile(first));
            folder = desk.current()["workspace"].toLongLong();
            session = desk.current()["id"].toLongLong();
            desk.saveDraft("first draft");
            desk.newSession(folder, "Pi");
            desk.saveDraft("second draft");
            desk.select(session); // Reopening must use the selection, even if another session is newer.
            desk.openWorkspace(QUrl::fromLocalFile(second));
            QCOMPARE(desk.current()["name"].toString(), "demo");
            QVERIFY(desk.current()["workspace"].toLongLong() != folder);
            QCOMPARE(desk.currentSessions().size(), 1);
            desk.openWorkspace(QUrl::fromLocalFile(first + "/../demo/"));
#ifdef Q_OS_UNIX
            const auto alias = workspace.filePath("alias");
            QVERIFY(QFile::link(first, alias));
            desk.openWorkspace(QUrl::fromLocalFile(alias));
#endif
            QCOMPARE(desk.workspaces().size(), 2);
            QCOMPARE(desk.current()["workspace"].toLongLong(), folder);
            QCOMPARE(desk.current()["name"].toString(), "demo");
            QCOMPARE(desk.current()["id"].toLongLong(), session);
            QCOMPARE(desk.currentSessions().size(), 2);
            QCOMPARE(desk.current()["draft"].toString(), "first draft");
            desk.openWorkspace(QUrl::fromLocalFile(second));
        }
        Workbench desk(path);
        QCOMPARE(desk.current()["path"].toString(), QFileInfo(second).canonicalFilePath());
        const auto other = desk.current()["workspace"];
        const auto archived = desk.current()["id"];
        desk.archive();
        QCOMPARE(desk.current()["workspace"].toLongLong(), folder);
        QCOMPARE(desk.current()["id"].toLongLong(), session);
        QCOMPARE(desk.currentSessions().size(), 2);
        desk.openWorkspace(QUrl::fromLocalFile(second));
        QCOMPARE(desk.current()["workspace"], other);
        QVERIFY(desk.current()["id"] != archived);
        desk.select(archived.toLongLong());
        QCOMPARE(desk.currentSessions().size(), 2);
        QCOMPARE(desk.workspaces().size(), 2);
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
        QTest::newRow("version 2") << 2 << "zh_CN" << "Relay 无法启动" << "版本不兼容" << "备份" << "移到";
        QTest::newRow("future version") << 4 << "zh_CN" << "Relay 无法启动" << "版本不兼容" << "备份" << "移到";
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
            const auto session = seed.openWorkspace(workspace.path()).value("id").toLongLong();
            for (int i = 0; i < 420; ++i)
                seed.addMessage(session, "assistant", i == 181 ? QString("needle 黄色 Ω") : QString::number(i));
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
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        const auto first = desk.current()["id"].toLongLong();
        desk.newSession(desk.current()["workspace"].toLongLong(), "Pi");
        const auto second = desk.current()["id"].toLongLong();
        desk.select(first);
        QSignalSpy warnings(&desk, &Workbench::notice);
        const auto count = desk.currentSessions().size();
        {
            auto other = QSqlDatabase::addDatabase("QSQLITE", "lock-holder");
            other.setDatabaseName(path);
            QVERIFY(other.open());
            QSqlQuery lock(other);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            QElapsedTimer blocked;
            blocked.start();
            desk.newSession(desk.current()["workspace"].toLongLong(), "Pi");
            QVERIFY(blocked.elapsed() < 1000);
            QCOMPARE(desk.currentSessions().size(), count);
            QCOMPARE(desk.current()["id"].toLongLong(), first);
            desk.saveDraft("keep me");
            QVERIFY(!desk.send("keep me"));
            QVERIFY(!desk.anyRunning());
            desk.select(second);
            QCOMPARE(desk.current()["id"].toLongLong(), first);
            QCOMPARE(desk.current()["draft"].toString(), "keep me");
            QTRY_VERIFY(warnings.count() > 0);
            QVERIFY(lock.exec("ROLLBACK"));

            // Reject the last write after the session change itself has succeeded.
            QVERIFY(lock.exec("CREATE TRIGGER reject_selection BEFORE INSERT ON state"
                              " BEGIN SELECT RAISE(ABORT,'selection failed'); END"));
            desk.newSession(desk.current()["workspace"].toLongLong(), "ACP");
            desk.archive();
            QCOMPARE(desk.current()["id"].toLongLong(), first);
            QVERIFY(lock.exec("DROP TRIGGER reject_selection"));
        }
        QSqlDatabase::removeDatabase("lock-holder");
        desk.select(second);
        QCOMPARE(desk.currentSessions().size(), count);
        QCOMPARE(desk.currentSessions().last().toMap()["id"].toLongLong(), first);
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
            id = store.openWorkspace(workspace.path()).value("id").toLongLong();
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
        const auto id = store.openWorkspace(workspace.path()).value("id").toLongLong();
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
        const auto id = store.openWorkspace(workspace.path()).value("id").toLongLong();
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
        const auto id = store.openWorkspace(workspace.path()).value("id").toLongLong();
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
        const auto session = store.openWorkspace(workspace.path()).value("id").toLongLong();
        const auto hit = store.addMessage(session, "user", "find me").id;
        for (int i = 0; i < 140; ++i)
            store.addMessage(session, "user", QString::number(i));
        Workbench desk(path);
        WorkbenchWindow ui;
        auto *window = ui.open(desk, language, {1400, 900});
        QVERIFY(window);
        desk.select(session, hit);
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
            desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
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
            desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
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
            desk.newSession(desk.current()["workspace"].toLongLong(), "Pi");
            QVERIFY(desk.current().value("id").toLongLong() != id);
            QVERIFY(lock.exec("BEGIN IMMEDIATE"));
            QTRY_VERIFY(desk.currentSessions().last().toMap().value("saving").toBool());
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

    void sessionHistory() {
        const auto db = workspace.filePath("sessions.sqlite");
        qint64 sid = 0;
        {
            Workbench desk(db);
            desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
            const auto folder = desk.current()["workspace"].toLongLong();
            const auto first = desk.current()["id"];
            desk.newSession(folder, "Pi");
            QCOMPARE(desk.currentSessions().size(), 2);
            sid = desk.current()["id"].toLongLong();
            desk.saveDraft("pi draft");
            QTest::qWait(475); // The single-shot autosave timer has fired before switching sessions.
            desk.pin(true);
            desk.rename("Pi history");
            desk.newSession(folder, "ACP");
            QVERIFY(!desk.current()["pinned"].toBool());
            QCOMPARE(desk.current()["title"].toString(), "New session");
            desk.configure("example", true, "high");
            QCOMPARE(desk.currentSessions().size(), 3);
            QCOMPARE(desk.currentSessions().first().toMap()["id"].toLongLong(), sid);
            QCOMPARE(desk.currentSessions().at(1).toMap()["model"].toString(), "example");
            desk.saveDraft("other");
            const auto acp = desk.current()["id"].toLongLong();
            desk.archive();
            QCOMPARE(desk.current()["draft"].toString(), "pi draft");
            desk.select(acp);
            QCOMPARE(desk.current()["draft"].toString(), "other");
            QCOMPARE(desk.current()["effort"].toString(), "");
            desk.profiles()->save("ACP", fixture, "--acp-location");
            desk.configure("", true);
            QVERIFY(desk.send("check-hidden-%_"));
            QTRY_VERIFY(desk.current()["waiting"].toBool());
            desk.archive();
            QCOMPARE(desk.current()["id"].toLongLong(), acp);
            QCOMPARE(desk.currentSessions().size(), 3);
            desk.decide(false);
            QTRY_VERIFY(!desk.anyRunning());
            desk.archive();
            desk.markDone(true);
            desk.archive();
            QCOMPARE(desk.current()["id"], first);
            QCOMPARE(desk.current()["status"].toString(), "open");
            QCOMPARE(desk.currentSessions().size(), 1);
            QSignalSpy results(&desk, &Workbench::historyReady);
            desk.searchHistory("%_");
            QTRY_COMPARE(results.size(), 1);
            QCOMPARE(results.takeFirst().first().toList().size(), 1);
            desk.searchHistory("CHECK-hidden");
            QTRY_COMPARE(results.size(), 1);
            const auto item = results.takeFirst().first().toList().first().toMap();
            QCOMPARE(item["id"].toLongLong(), acp);
            QCOMPARE(item["title"].toString(), "check-hidden-%_");
            QVERIFY(item["archived"].toBool());
            desk.select(sid);
            QCOMPARE(desk.current()["status"].toString(), "done");
            QVERIFY(desk.current()["pinned"].toBool());
            QCOMPARE(desk.current()["title"].toString(), "Pi history");
            QCOMPARE(desk.currentSessions().size(), 2);
            QCOMPARE(desk.workspaces().size(), 1);
        }
        Workbench desk(db);
        QCOMPARE(desk.current()["id"].toLongLong(), sid);
        QCOMPARE(desk.current()["draft"].toString(), "pi draft");
        QVERIFY(!desk.current()["archived"].toBool());
    }

    void stopBackgroundAgent() {
        Workbench desk(":memory:");
        const auto checkWorkspaceBusy = [&desk](bool expected) {
            const auto workspaces = desk.workspaces();
            QCOMPARE(workspaces.size(), 1);
            const auto row = workspaces.first().toMap();
            QCOMPARE(row.value("busy"), QVariant(expected));
        };
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        desk.profiles()->save("Codex", fixture);
        QVERIFY(desk.send("wait"));
        QTRY_COMPARE(desk.messages()->rowCount(), 2);
        desk.newSession(desk.current()["workspace"].toLongLong(), "Pi");
        const auto id = desk.current()["id"];
        QVERIFY(!desk.current()["busy"].toBool());
        checkWorkspaceBusy(true);
        QVERIFY(desk.anyRunning());
        desk.archive();
        QVERIFY(desk.current()["id"] != id);
        QCOMPARE(desk.currentSessions().size(), 1);
        QVERIFY(desk.current()["busy"].toBool());
        desk.archive();
        checkWorkspaceBusy(true);
        desk.stopAll();
        QTRY_VERIFY(!desk.anyRunning());
        checkWorkspaceBusy(false);
    }

    void worktreeAliasesRollback() {
        const auto db = workspace.filePath("aliases.sqlite");
        Store store(db);
        const auto root = workspace.filePath("atlas-topic");
        const auto alias = workspace.filePath("atlas-Topic");
        const auto child = alias + "/missing";
        // Seed distinct saved spellings before the replacement checkout exists.
        const auto original = store.openWorkspace(root);
        const auto other = store.openWorkspace(alias);
        const auto nested = store.openWorkspace(child);
        QVERIFY(original["workspace"] != other["workspace"]);
        QVERIFY(store.saveDraft(other["id"].toLongLong(), "preserved"));
        QVERIFY(QDir().mkpath(root));
        if (!QFileInfo::exists(alias)) {
#ifdef Q_OS_UNIX
            QVERIFY(QFile::link(root, alias));
#else
            QSKIP("A case-insensitive volume or directory symlinks are required");
#endif
        }
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("worktree-rollback"); });
        auto connection = QSqlDatabase::addDatabase("QSQLITE", "worktree-rollback");
        connection.setDatabaseName(db);
        QVERIFY(connection.open());
        QSqlQuery sql(connection);
        QVERIFY(sql.exec("CREATE TRIGGER reject_session BEFORE INSERT ON sessions"
                         " BEGIN SELECT RAISE(ABORT,'session failed'); END"));
        QVERIFY(store.registerWorktree(root, true).isEmpty());
        QCOMPARE(store.openSessions().size(), 3);
        QCOMPARE(store.openWorkspace(root)["id"], original["id"]);
        QCOMPARE(store.openWorkspace(alias)["id"], other["id"]);
        QCOMPARE(store.openWorkspace(child)["id"], nested["id"]);
        QVERIFY(sql.exec("DROP TRIGGER reject_session"));

        const auto fresh = store.registerWorktree(root, true);
        QCOMPARE(fresh["workspace"], original["workspace"]);
        QCOMPARE(store.openSessions().size(), 1);
        QCOMPARE(store.openWorkspace(alias)["id"], fresh["id"]);
        const auto history = store.session(other["id"].toLongLong());
        QCOMPARE(history["workspace"], fresh["workspace"]);
        QCOMPARE(history["draft"].toString(), "preserved");
        QVERIFY(history["archived"].toBool());
        QVERIFY(store.session(nested["id"].toLongLong())["archived"].toBool());
        QVERIFY(store.openWorkspace(child)["id"] != nested["id"]);
    }

    void archiveWithStaleNavigation() {
        const auto db = workspace.filePath("archive-pending.sqlite");
        Workbench desk(db);
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        const auto folder = desk.current()["workspace"].toLongLong();
        desk.newSession(folder, "Pi");
        const auto active = desk.current()["id"].toLongLong();
        const auto path = desk.current()["path"].toString();
        const auto cleanup = qScopeGuard([] { QSqlDatabase::removeDatabase("archive-pending"); });
        auto connection = QSqlDatabase::addDatabase("QSQLITE", "archive-pending");
        connection.setDatabaseName(db);
        QVERIFY(connection.open());
        QSqlQuery sql(connection);
        QVERIFY(sql.exec("BEGIN IMMEDIATE"));
        desk.repository()->worktreeCreated(path, {});
        // The sidebar still shows a sibling that is no longer a fallback in SQLite.
        QVERIFY(sql.exec(QString("UPDATE sessions SET archived=1 WHERE id<>%1").arg(active)));
        QVERIFY(sql.exec("COMMIT"));
        QCOMPARE(desk.currentSessions().size(), 2);
        desk.archive();
        QCOMPARE(desk.current()["id"].toLongLong(), active);
        QVERIFY(desk.noticeText().contains("retrying"));
        QVERIFY(sql.exec("SELECT id FROM sessions WHERE archived=0"));
        QVERIFY(sql.next());
        QCOMPARE(sql.value(0).toLongLong(), active);
        QVERIFY(!sql.next());
        QVERIFY(desk.prepareClose());
        QVERIFY(desk.current()["id"].toLongLong() != active);
    }

    void registerWorktreeDuringTurn_data() {
        QTest::addColumn<bool>("nested");
        QTest::newRow("root") << false;
        QTest::newRow("subfolder") << true;
    }

    void registerWorktreeDuringTurn() {
        QFETCH(bool, nested);
        Workbench desk(":memory:");
        const auto root = workspace.filePath("checkout");
        QVERIFY(QDir().mkpath(root + "/src"));
        const auto path = QFileInfo(root).canonicalFilePath();
        desk.openWorkspace(QUrl::fromLocalFile(nested ? path + "/src" : path));
        const auto running = desk.current()["id"].toLongLong();
        desk.profiles()->save("Codex", fixture);
        QVERIFY(desk.send("wait"));
        QTRY_COMPARE(desk.messages()->rowCount(), 2);
        desk.newSession(desk.current()["workspace"].toLongLong(), "Pi");
        const auto old = desk.current()["id"].toLongLong();
        desk.configure("old model", true);
        desk.saveDraft("old draft");
        QSignalSpy finished(&desk, &Workbench::worktreeFinished);
        desk.repository()->worktreeCreated(path, {});
        QCOMPARE(finished.size(), 1);
        QCOMPARE(finished.first().first().toLongLong(), 0);
        QCOMPARE(desk.currentSessions().size(), 2);
        const auto target = desk.current()["workspace"].toLongLong();
        desk.newSession(target, "Pi");
        QCOMPARE(desk.current()["id"].toLongLong(), old);
        QCOMPARE(desk.current()["draft"].toString(), "old draft");
        QCOMPARE(desk.currentSessions().size(), 2);
        QVERIFY(!desk.send("old context"));
        const auto other = workspace.filePath("unrelated");
        QVERIFY(QDir().mkpath(other));
        desk.openWorkspace(QUrl::fromLocalFile(other));
        desk.newSession(desk.current()["workspace"].toLongLong(), "Pi");
        QCOMPARE(desk.currentSessions().size(), 2);
        const auto foreground = desk.current()["id"];
        desk.newSession(target, "Codex");
        QCOMPARE(desk.current()["id"], foreground);
        desk.select(running);
        QVERIFY(desk.current()["busy"].toBool());
        desk.stop();
        desk.select(old);
        QTRY_COMPARE(desk.currentSessions().size(), 1);
        QCOMPARE(desk.current()["path"].toString(), path);
        QVERIFY(desk.current()["id"].toLongLong() != old);
        QVERIFY(!desk.current()["writable"].toBool());
        QVERIFY(desk.current()["draft"].toString().isEmpty());
        desk.select(old);
        QCOMPARE(desk.current()["draft"].toString(), "old draft");
    }

    void searchUntitledSessions() {
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        desk.newSession(desk.current()["workspace"].toLongLong(), "Codex");
        const auto session = desk.current()["id"];
        const auto title = desk.current()["title"].toString();
        QSignalSpy results(&desk, &Workbench::historyReady);
        for (const bool archived : {false, true}) {
            if (archived)
                desk.archive();
            desk.searchHistory(title);
            QCOMPARE(results.size(), 1);
            const auto rows = results.takeFirst().first().toList();
            QCOMPARE(rows.size(), 1);
            QCOMPARE(rows.first().toMap()["id"], session);
            QCOMPARE(rows.first().toMap()["title"].toString(), title);
            QCOMPARE(rows.first().toMap()["archived"].toBool(), archived);
        }
    }

    void archiveLastSession() {
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        const auto folder = desk.current()["workspace"];
        desk.rename("Alpha");
        const auto local = desk.current()["id"].toLongLong();
        QSignalSpy results(&desk, &Workbench::historyReady);
        desk.searchHistory("");
        QCOMPARE(results.takeFirst().first().toList().size(), 1);
        desk.archive();
        QCOMPARE(desk.workspaces().size(), 1);
        QVERIFY(desk.current()["id"].toLongLong() != local);
        QCOMPARE(desk.current()["workspace"], folder);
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
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        desk.newSession(desk.current()["workspace"].toLongLong(), "ACP");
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
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        if (agent == "Pi") {
            desk.newSession(desk.current()["workspace"].toLongLong(), agent);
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
                desk.openWorkspace(local);
                desk.openWorkspace(local);
                QCOMPARE(desk.workspaces().size(), 1);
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
        const auto session = seed.openWorkspace(workspace.path()).value("id").toLongLong();
        auto row = seed.addMessage(session, "assistant", body, {}, "running");
        desk.select(session);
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
        desk.select(session, hit["matchId"].toLongLong(), hit["matchOffset"].toInt());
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
        qint64 session = 0;
        {
            Store seed(db);
            session = seed.openWorkspace(workspace.path()).value("id").toLongLong();
            seed.addMessage(session, "terminal", "build", body, "completed");
            seed.addMessage(session, "assistant", body, {}, "completed");
        }
        Language language(false, "zh_CN");
        Workbench desk(db);
        desk.select(session);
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
            desk.select(session, hit["matchId"].toLongLong(), hit["matchOffset"].toInt());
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
        QVERIFY(findItem(root, "openFolder"));
        QCOMPARE(findItem(root, "openFolder")->property("text").toString(), "Open folder");
        checkShortcuts(win);
        QVERIFY(click(win, "settings"));
        QVERIFY(click(win, "language_zh_CN"));
        QVERIFY(click(win, "saveSettings"));
        QTRY_COMPARE(findItem(root, "openFolder")->property("text").toString(), "打开文件夹");
        QVERIFY(click(win, "openFolder"));
        auto *folder = win->findChild<QObject *>("folderPicker");
        QVERIFY(folder);
        QTRY_VERIFY(folder->property("visible").toBool());
        QMetaObject::invokeMethod(folder, "reject");
        QTRY_VERIFY(!folder->property("visible").toBool());
        QVERIFY(desk.workspaces().isEmpty());
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        QTRY_VERIFY(findItem(root, "editor"));
        QCOMPARE(desk.current()["title"].toString(), "新会话");
        QCOMPARE(desk.messages()->rowCount(), 0);
        language.setChoice("en");
        QCOMPARE(desk.current()["title"].toString(), "New session");
        QCOMPARE(ui.warnings.size(), 0);
    }

    void sidebarSessions() {
        Language language(false, "en");
        Workbench desk(":memory:");
        const auto atlas = workspace.filePath("Atlas");
        const auto relay = workspace.filePath("Relay");
        QVERIFY(QDir().mkpath(atlas));
        QVERIFY(QDir().mkpath(relay));
        desk.openWorkspace(QUrl::fromLocalFile(atlas));
        const auto folder = desk.current()["workspace"].toString();
        const auto first = desk.current()["id"].toString();
        desk.rename("Review search suggestions for the product catalog");
        desk.pin(true);
        desk.saveDraft("unsent");
        desk.openWorkspace(QUrl::fromLocalFile(relay));
        const auto other = desk.current()["id"].toString();
        desk.rename("Update documentation");
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {1280, 800});
        QVERIFY(win);
        auto *root = win->contentItem();
        QTRY_VERIFY(findItem(root, "session_" + first));
        QVERIFY(!findItem(root, "agent_" + other));
        QVERIFY(click(win, "workspace_" + folder));
        QTRY_VERIFY(!findItem(root, "session_" + first));
        QCOMPARE(desk.current()["id"].toString(), other);
        QVERIFY(click(win, "newSession_" + folder));
        QVERIFY(click(win, "option_Pi"));
        QTRY_COMPARE(desk.current()["agent"].toString(), "Pi");
        QCOMPARE(desk.current()["workspace"].toString(), folder);
        QCOMPARE(desk.currentSessions().size(), 2);
        const auto pi = desk.current()["id"].toString();
        QTRY_VERIFY(findItem(root, "session_" + first));
        QVERIFY(click(win, "sessionActions"));
        QVERIFY(click(win, "option_rename"));
        QTRY_VERIFY(findItem(root, "name"));
        findItem(root, "name")->setProperty("text", "Improve caching");
        QVERIFY(click(win, "saveName"));
        QTRY_COMPARE(desk.current()["title"].toString(), "Improve caching");
        QVERIFY(click(win, "session_" + first));
        QCOMPARE(desk.current()["draft"].toString(), "unsent");
        QVERIFY(click(win, "workspace_" + folder));
        QVERIFY(click(win, "filterSessions"));
        QTRY_VERIFY(findItem(root, "sessionFilter"));
        findItem(root, "sessionFilter")->setProperty("text", "CACHING");
        QTRY_VERIFY(findItem(root, "session_" + pi));
        QVERIFY(!findItem(root, "session_" + first));
        QVERIFY(!findItem(root, "session_" + other));
        QVERIFY(click(win, "session_" + pi));
        QTRY_COMPARE(desk.current()["id"].toString(), pi);
        QTRY_VERIFY(findItem(root, "session_" + other));
        QTest::keyClick(win, Qt::Key_N, Qt::ControlModifier);
        QTRY_COMPARE(desk.currentSessions().size(), 3);
        QCOMPARE(desk.current()["workspace"].toString(), folder);
        QCOMPARE(desk.current()["agent"].toString(), "Pi");
        QVERIFY(click(win, "session_" + other));
        QCOMPARE(desk.currentSessions().size(), 1);
        QCOMPARE(desk.current()["title"].toString(), "Update documentation");
        QCOMPARE(ui.warnings.size(), 0);
    }

    void sidebarScrollPosition() {
        Language language(false, "en");
        Workbench desk(":memory:");
        qint64 first = 0;
        QString folder, session;
        for (int i = 0; i < 30; ++i) {
            const auto path = workspace.filePath(QString("folder-%1").arg(i, 2, 10, QChar('0')));
            QVERIFY(QDir().mkpath(path));
            desk.openWorkspace(QUrl::fromLocalFile(path));
            if (i == 0) {
                first = desk.current()["id"].toLongLong();
                // Exercise a long block of sessions followed by short folder groups.
                const auto workspaceId = desk.current()["workspace"].toLongLong();
                for (int j = 0; j < 20; ++j)
                    desk.newSession(workspaceId, "Codex");
            }
            if (i == 26) {
                folder = "workspace_" + desk.current()["workspace"].toString();
                session = "session_" + desk.current()["id"].toString();
            }
        }
        const auto last = "session_" + desk.current()["id"].toString();
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {1280, 600});
        QVERIFY(win);
        auto *list = findItem(win->contentItem(), "sessionList");
        QVERIFY(list);
        QTRY_VERIFY(visibleInList(list, last));
        desk.rename("Last session");
        win->grabWindow();
        QVERIFY(visibleInList(list, last));
        desk.select(first);
        QTRY_VERIFY(visibleInList(list, "session_" + QString::number(first)));
        QVERIFY(QMetaObject::invokeMethod(list, "positionViewAtEnd"));
        QTRY_VERIFY(visibleInList(list, last));
        desk.rename("First session");
        win->grabWindow();
        QVERIFY(visibleInList(list, last));
        QVERIFY(visibleInList(list, folder));
        QVERIFY(click(win, folder));
        QTRY_VERIFY(!visibleInList(list, session));
        QVERIFY(visibleInList(list, folder));
        QVERIFY(click(win, folder));
        QTRY_VERIFY(visibleInList(list, session));
        desk.rename("Updated title");
        QTRY_VERIFY(visibleInList(list, session));
        QVERIFY(click(win, session));
        QCOMPARE("session_" + desk.current()["id"].toString(), session);
        QTest::keyClick(win, Qt::Key_N, Qt::ControlModifier);
        QTRY_COMPARE(desk.currentSessions().size(), 2);
        QTRY_VERIFY(visibleInList(list, "session_" + desk.current()["id"].toString()));
        QCOMPARE(ui.warnings.size(), 0);
    }

    void sidebarSessionOrder() {
        Language language(false, "en");
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
        const auto folder = desk.current()["workspace"].toLongLong();
        const auto first = desk.current()["id"].toLongLong();
        const auto name = "session_" + QString::number(first);
        desk.saveDraft("first draft");
        for (int i = 1; i < 45; ++i)
            desk.newSession(folder, "Codex");
        QSet<QString> titles;
        for (const auto &row : desk.currentSessions())
            titles.insert(row.toMap()["title"].toString());
        QCOMPARE(titles.size(), 45);
        desk.select(first);
        QCOMPARE(desk.current()["draft"].toString(), "first draft");
        const auto title = desk.current()["title"].toString();
        QCOMPARE(desk.currentSessions().last().toMap()["title"].toString(), title);
        WorkbenchWindow ui;
        auto *win = ui.open(desk, language, {1280, 800});
        QVERIFY(win);
        auto *list = findItem(win->contentItem(), "sessionList");
        QVERIFY(list);
        QTRY_VERIFY(visibleInList(list, name));
        desk.pin(true);
        QCOMPARE(desk.currentSessions().first().toMap()["title"].toString(), title);
        QTRY_VERIFY(visibleInList(list, name));
        desk.pin(false);
        QTRY_VERIFY(visibleInList(list, name));
        desk.rename("First task");
        QCOMPARE(desk.currentSessions().last().toMap()["title"].toString(), "First task");
        desk.profiles()->save("Codex", fixture);
        QVERIFY(desk.send("wait"));
        QTRY_COMPARE(desk.messages()->rowCount(), 2);
        QCOMPARE(desk.currentSessions().first().toMap()["id"].toLongLong(), first);
        QVERIFY(visibleInList(list, name));
        // A background update must respect a subsequent manual scroll.
        QVERIFY(QMetaObject::invokeMethod(list, "positionViewAtEnd"));
        QTRY_VERIFY(!visibleInList(list, name));
        desk.stop();
        QTRY_VERIFY(!desk.anyRunning());
        QVERIFY(!visibleInList(list, name));
        QCOMPARE(ui.warnings.size(), 0);
    }

    void shortcutsDuringGeneration() {
        Language language(false, "en");
        Workbench desk(":memory:");
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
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
        QCOMPARE(win->property("page").toString(), "chat");
        QTest::keyClick(win, Qt::Key_T, Qt::ControlModifier);
        QTRY_COMPARE(desk.currentSessions().size(), 2);
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QTRY_COMPARE(desk.currentSessions().size(), 1);
        QCOMPARE(ui.warnings.size(), 0);
    }

    void shortcutsWhileSaving() {
        const auto path = workspace.filePath("shortcuts.sqlite");
        Language language(false, "en");
        Workbench desk(path);
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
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

        // Escape can still dismiss an overlay while the save is pending.
        QTest::keyClick(win, Qt::Key_B, Qt::ControlModifier);
        QTRY_VERIFY(win->property("overlayOpen").toBool());
        checkShortcuts(win, {.busy = true, .escape = true});
        QTest::keyClick(win, Qt::Key_Escape);
        QTRY_VERIFY(!win->property("overlayOpen").toBool());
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
        desk.openWorkspace(QUrl::fromLocalFile(workspace.path()));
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
            const auto id = seed.openWorkspace(workspace.path()).value("id").toLongLong();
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
        QVERIFY(!findItem(root, "runCommand"));
        QVERIFY(!findItem(root, "commandTab"));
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
        const auto folder = desk.current()["workspace"].toString();
        QVERIFY(click(win, "newSession_" + folder));
        QTRY_VERIFY(findItem(root, "option_Pi"));
        QVERIFY(!findItem(root, "option_command"));
        QVERIFY(click(win, "option_Pi"));
        QTRY_COMPARE(desk.messages()->rowCount(), 0);
        QCOMPARE(desk.current()["agent"].toString(), "Pi");
        checkShortcuts(win, {.multipleSessions = true, .closeAction = "归档会话"});
        QTest::keyClick(win, Qt::Key_Tab, Qt::ControlModifier);
        QTRY_COMPARE(desk.current()["agent"].toString(), "Codex");
        QTest::keyClick(win, Qt::Key_Tab, Qt::ControlModifier | Qt::ShiftModifier);
        QTRY_COMPARE(desk.current()["agent"].toString(), "Pi");
        desk.configure("", true);
        QVERIFY(click(win, "editor"));
        QTest::keyClick(win, Qt::Key_Slash);
        QTRY_VERIFY(findItem(root, "suggestion_0"));
        QVERIFY(click(win, "suggestion_0"));
        QTRY_COMPARE(desk.currentSessions().size(), 3);
        QCOMPARE(desk.current()["agent"].toString(), "Pi");
        QVERIFY(!desk.current()["writable"].toBool());
        QTest::keyClick(win, Qt::Key_W, Qt::ControlModifier);
        QTRY_COMPARE(desk.currentSessions().size(), 2);
        QVERIFY(desk.current()["writable"].toBool());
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
        QVERIFY(click(win, "newSession"));
        QTRY_COMPARE(desk.currentSessions().size(), 3);
        QCOMPARE(desk.current()["workspace"].toString(), folder);
        QCOMPARE(desk.workspaces().size(), 1);
        QTRY_VERIFY(!desk.repository()->busy());
        QVERIFY(click(win, "newSession_" + folder));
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
