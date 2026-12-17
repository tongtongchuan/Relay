#include "ChatFixtures.h"
#include "CodexTestUtils.h"
#include "CodexConnection.h"

#include <QAbstractItemModelTester>
#include <QClipboard>
#include <QInputMethodEvent>
#include <QQmlApplicationEngine>
#include <QQuickItem>
#include <QQuickWindow>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTest>

#include <algorithm>
#include <memory>

using relay::CodexConnection;
using relay::MessageModel;

class ChatTest : public QObject
{
    Q_OBJECT

private:
    QTemporaryDir m_root;
    QString m_folder;
    QString m_peer;
    std::unique_ptr<CodexConnection> m_client;
    std::unique_ptr<QQmlApplicationEngine> m_engine;
    QQuickWindow *m_window = nullptr;
    QQuickItem *m_draft = nullptr;
    QQuickItem *m_timeline = nullptr;

    void connectPeer(const QByteArray &scenario, int timeoutMs = 2000)
    {
        QVERIFY(qputenv("RELAY_TEST_SCENARIO", scenario));
        m_client = std::make_unique<CodexConnection>(timeoutMs);
        m_client->start(m_peer);
        QTRY_VERIFY(m_client->connected());
        QVERIFY(!m_client->sendMessage("no project"));
    }

    void open(const QByteArray &scenario, int timeoutMs = 2000)
    {
        connectPeer(scenario, timeoutMs);
        m_client->startThread(m_folder);
        QVERIFY(!m_client->sendMessage("opening"));
        QTRY_COMPARE(m_client->threadId(), "chat-1");
    }

    bool openWindow(const QByteArray &scenario)
    {
        open(scenario);
        m_engine = std::make_unique<QQmlApplicationEngine>();
        m_engine->setInitialProperties({{"connection", QVariant::fromValue(m_client.get())}});
        m_engine->load(QUrl::fromLocalFile(QFINDTESTDATA("../qml/Main.qml")));
        if (m_engine->rootObjects().size() != 1)
            return false;
        m_window = qobject_cast<QQuickWindow *>(m_engine->rootObjects().first());
        if (!m_window || !QTest::qWaitForWindowExposed(m_window))
            return false;
        m_draft = m_window->findChild<QQuickItem *>("draft");
        m_timeline = m_window->findChild<QQuickItem *>("timeline");
        return m_draft && m_timeline && QTest::qWaitFor([this] { return m_draft->hasActiveFocus(); });
    }

    QString body(int row) const
    {
        const auto *model = m_client->messages();
        return model->index(row, 0).data(MessageModel::Body).toString();
    }

    bool waitWithoutGuiEvents(const QString &marker) const
    {
        const auto path = QDir(m_folder).filePath(marker);
        QDeadlineTimer deadline(3000);
        while (!QFileInfo::exists(path) && !deadline.hasExpired())
            QTest::qSleep(5);
        return QFileInfo::exists(path);
    }

private slots:
    void initTestCase()
    {
        QVERIFY(m_root.isValid());
        m_folder = m_root.filePath(QStringLiteral("中文 项目"));
        QVERIFY(QDir().mkpath(m_folder));
        m_peer = QStandardPaths::findExecutable("relay_codex_peer",
                                                {QCoreApplication::applicationDirPath()});
        QVERIFY(!m_peer.isEmpty());
        QVERIFY(qputenv("RELAY_TEST_FOLDER", m_folder.toLocal8Bit()));
    }

    void init()
    {
        QTest::failOnWarning(QRegularExpression(".*"));
        relay::test::clearPeerEnvironment();
    }

    void cleanup()
    {
        m_engine.reset();
        if (m_client) {
            QSignalSpy stopped(m_client.get(), &CodexConnection::stopped);
            m_client->shutdown();
            QTRY_COMPARE(stopped.size(), 1);
            m_client.reset();
        }
    }

    void accountPermission_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<bool>("allowed");
        for (const auto *name : {"thread-open", "turn-sign-out", "turn-sign-out-queued", "turn-unknown",
                                 "turn-sign-out-last-read", "turn-sign-out-after-last-read"})
            QTest::newRow(name) << QByteArray(name) << false;
        for (const auto *name : {"turn-chat", "turn-api-key", "turn-bedrock", "turn-gcp", "turn-no-auth"})
            QTest::newRow(name) << QByteArray(name) << true;
    }

    void accountPermission()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(bool, allowed);
        open(scenario);
        QCOMPARE(m_client->accountReady(), allowed);
        QCOMPARE(m_client->canSend(), allowed);
        QCOMPARE(m_client->sendMessage("first"), allowed);
        QTRY_VERIFY(!m_client->turnActive());
        QCOMPARE(m_client->messages()->rowCount(), allowed ? 2 : 0);
    }

    void sendQueuedBehindSignOut()
    {
        connectPeer("turn-sign-out-stale-send", 5000);
        auto &client = *m_client;
        bool submitted = false;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            if (!submitted && client.canSend()) {
                submitted = true;
                QVERIFY(client.sendMessage("stale account"));
            }
        });
        client.startThread(m_folder);
        // Leave the chat confirmation and subsequent sign-out in the GUI queue
        // until the peer has seen the worker's refresh request.
        QVERIFY(waitWithoutGuiEvents("refresh-pending"));
        QTRY_VERIFY(submitted && !client.turnActive());
        QVERIFY(client.turnError().contains("not sent"));
        QVERIFY(client.connected() && !client.canSend());
        QCOMPARE(client.messages()->rowCount(), 0);
    }

    void malformedSnapshotUnlocksChat_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::newRow("completion") << QByteArray("turn-bad-snapshot");
        QTest::newRow("confirmation after completion") << QByteArray("turn-bad-confirmation-items");
    }

    void malformedSnapshotUnlocksChat()
    {
        QFETCH(QByteArray, scenario);
        QVERIFY(openWindow(scenario));
        QSignalSpy accepted(m_client.get(), &CodexConnection::messageAccepted);
        for (int n = 1; n <= 2; ++n) {
            m_draft->setProperty("text", "prompt");
            QTest::keyClick(m_window, Qt::Key_Return);
            QTRY_VERIFY(!m_client->turnActive());
            QCOMPARE(accepted.size(), n);
            QVERIFY(m_draft->property("text").toString().isEmpty());
            QVERIFY(m_client->canSend());
            QCOMPARE(body(n * 2 - 2), "prompt");
            QCOMPARE(body(n * 2 - 1), QString("Reply %1\nprompt").arg(n));
            QVERIFY(m_client->protocolWarning().contains("turn"));
        }
        m_client->startThread(m_folder);
        QTRY_COMPARE(m_client->threadId(), "chat-2");
    }

    void reusedThreadId_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::newRow("no settings update") << QByteArray("turn-reused-thread");
        QTest::newRow("unchanged folder") << QByteArray("turn-reused-echo");
    }

    void reusedThreadId()
    {
        QFETCH(QByteArray, scenario);
        QVERIFY(openWindow(scenario));
        auto &client = *m_client;
        const auto previous = client.workingDirectory();
        const auto next = m_folder + "/second";
        QVERIFY(QDir().mkpath(next));
        QVERIFY(client.sendMessage("first"));
        QTRY_VERIFY(client.canSend());
        client.startThread(next);
        QTRY_VERIFY(!client.startingThread());
        QCOMPARE(client.workingDirectory(), previous);
        QCOMPARE(client.threadId(), "chat-1");
        QVERIFY(client.threadError().contains("current chat"));
        auto *directory = m_window->findChild<QQuickItem *>("workingDirectory");
        QVERIFY(directory && directory->isVisible());
        QCOMPARE(directory->property("text"), previous);
        QCOMPARE(body(1), "Reply 1\nfirst");
        auto *status = m_window->findChild<QQuickItem *>("draftStatus");
        QVERIFY(status && status->property("text").toString().contains("test-model-1"));

        // The peer expects a follow-up on the original chat before any unsubscribe.
        QVERIFY(client.sendMessage("follow-up"));
        QTRY_VERIFY(client.canSend());
        QCOMPARE(body(3), "Reply 2\nfollow-up");
        client.startThread(next);
        QTRY_COMPARE(client.threadId(), "chat-3");
        QTRY_VERIFY(client.canSend());
        QCOMPARE(client.workingDirectory(), next + QStringLiteral("/实际 3"));
        QVERIFY(status->property("text").toString().contains("test-model-3"));
        QVERIFY(client.threadError().isEmpty());
        QCOMPARE(client.messages()->rowCount(), 0);
    }

    void settingsDuringSwitch_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::newRow("folder before reused ID") << QByteArray("turn-reused-cwd-before");
        QTest::newRow("folder after reused ID") << QByteArray("turn-reused-cwd-after");
        QTest::newRow("model before reused ID") << QByteArray("turn-reused-model");
        QTest::newRow("folder before distinct ID") << QByteArray("turn-distinct-thread");
    }

    void settingsDuringSwitch()
    {
        QFETCH(QByteArray, scenario);
        QVERIFY(openWindow(scenario));
        auto &client = *m_client;
        const auto previous = client.workingDirectory();
        const auto next = m_folder + "/second";
        QVERIFY(QDir().mkpath(next));
        QVERIFY(client.sendMessage("first"));
        QTRY_VERIFY(client.canSend());
        m_draft->setProperty("text", "unsent draft");
        const bool late = scenario == "turn-reused-cwd-after";
        bool queued = false;
        bool mixed = false;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            if (client.threadId() != "chat-1")
                return;
            mixed |= client.workingDirectory() != previous || client.modelName() != "test-model-1";
            if (late && !queued && client.canSend()) {
                queued = true;
                QVERIFY(client.sendMessage("unsent draft"));
            }
        });
        client.startThread(next);
        if (late)
            QVERIFY(waitWithoutGuiEvents(scenario));
        QTRY_VERIFY(!client.startingThread());
        const bool reused = scenario != "turn-distinct-thread";
        if (reused) {
            if (late) {
                QVERIFY(queued);
                QTRY_VERIFY(!client.turnActive());
                QVERIFY(client.turnError().contains("not sent"));
            }
            QVERIFY(!mixed);
            QVERIFY(!client.canSend());
            QCOMPARE(client.threadId(), "chat-1");
            QCOMPARE(client.workingDirectory(), previous);
            QVERIFY(client.threadError().contains("conflicting"));
            QCOMPARE(body(1), "Reply 1\nfirst");
            auto *send = m_window->findChild<QQuickItem *>("send");
            QVERIFY(send && !send->isEnabled());
            QVERIFY(!client.sendMessage("unsafe follow-up"));
            client.startThread(m_folder + "/missing");
            QTRY_VERIFY(!client.startingThread());
            QVERIFY(!client.canSend());
            client.startThread(next);
        }
        QTRY_COMPARE(client.threadId(), reused ? "chat-3" : "chat-2");
        QTRY_VERIFY(client.canSend());
        QVERIFY(!mixed);
        QVERIFY(client.threadError().isEmpty());
        QCOMPARE(client.workingDirectory(), next + (reused ? QStringLiteral("/实际 3")
                                                          : QStringLiteral("/实际 2")));
        QCOMPARE(client.messages()->rowCount(), 0);
        QCOMPARE(m_draft->property("text"), "unsent draft");
    }

    void sendDestination_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<QString>("model");
        QTest::newRow("effective model") << QByteArray("turn-chat") << QString("test-model-1");
        QTest::newRow("model omitted") << QByteArray("turn-no-model") << QString("Unknown model");
    }

    void sendDestination()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(QString, model);
        QVERIFY(openWindow(scenario));
        auto *status = m_window->findChild<QQuickItem *>("draftStatus");
        QVERIFY(status && status->isVisible());
        const auto text = status->property("text").toString();
        QVERIFY(text.contains("Read-only") && text.contains("test-provider") && text.contains(model));
        QVERIFY(!status->property("truncated").toBool());
        QVERIFY(m_client->canSend());
        QVERIFY(m_client->sendMessage("first"));
        QTRY_VERIFY(m_client->canSend());
        QCOMPARE(status->property("text").toString(), text);
    }

    void updatedDestination_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<bool>("valid");
        QTest::newRow("active then unrelated") << QByteArray("turn-settings") << true;
        QTest::newRow("folder alone") << QByteArray("turn-settings-cwd-alone") << true;
        QTest::newRow("invalid folder") << QByteArray("turn-settings-invalid-cwd") << false;
        QTest::newRow("malformed settings") << QByteArray("turn-settings-invalid") << false;
    }

    void updatedDestination()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(bool, valid);
        QVERIFY(openWindow(scenario));
        auto &client = *m_client;
        const auto folder = client.workingDirectory();
        QVERIFY(client.sendMessage("first"));
        QTRY_VERIFY(client.canSend());
        QCOMPARE(client.protocolWarning().isEmpty(), valid);
        const bool modelChanged = scenario == "turn-settings";
        QCOMPARE(client.modelProvider(), modelChanged ? "new-provider" : "test-provider");
        QCOMPARE(client.modelName(), modelChanged ? "new-model" : "test-model-1");
        QCOMPARE(client.workingDirectory(), valid ? m_folder : folder);
        auto *directory = m_window->findChild<QQuickItem *>("workingDirectory");
        QVERIFY(directory && directory->isVisible());
        QCOMPARE(directory->property("text"), client.workingDirectory());
        auto *project = m_window->findChild<QQuickItem *>("currentProject");
        QVERIFY(project);
        QCOMPARE(project->property("text"), QDir(client.workingDirectory()).dirName());
        QCOMPARE(client.threadId(), "chat-1");
        auto *status = m_window->findChild<QQuickItem *>("draftStatus");
        QVERIFY(status && status->property("text").toString().contains(
                              client.modelProvider() + " / " + client.modelName()));
        QVERIFY(client.sendMessage("follow-up"));
        QTRY_VERIFY(client.canSend());
        QCOMPARE(body(1), "Reply 1\nfirst");
        QCOMPARE(body(3), "Reply 2\nfollow-up");
        client.startThread(m_folder);
        QTRY_COMPARE(client.threadId(), "chat-2");
        QCOMPARE(client.modelProvider(), "test-provider");
        QCOMPARE(client.modelName(), "test-model-2");
    }

    void sendQueuedBehindSettingsChange_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::newRow("model only") << QByteArray("turn-settings-model");
        QTest::newRow("provider only") << QByteArray("turn-settings-provider");
        QTest::newRow("folder only") << QByteArray("turn-settings-cwd");
        QTest::newRow("ChatGPT to API key") << QByteArray("turn-account-api-key");
        QTest::newRow("another ChatGPT account") << QByteArray("turn-account-chatgpt");
    }

    void sendQueuedBehindSettingsChange()
    {
        QFETCH(QByteArray, scenario);
        QVERIFY(openWindow(scenario));
        auto &client = *m_client;
        auto *composer = m_window->findChild<QQuickItem *>("composer");
        QVERIFY(composer);
        const auto folder = client.workingDirectory();
        QVERIFY(folder != m_folder);
        QVERIFY(client.sendMessage("first"));
        QVERIFY(waitWithoutGuiEvents(scenario));
        bool submitted = false;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            if (!submitted && client.canSend()) {
                submitted = true;
                QCOMPARE(client.account(), "ChatGPT");
                QCOMPARE(client.modelProvider(), "test-provider");
                QCOMPARE(client.modelName(), "test-model-1");
                QCOMPARE(client.workingDirectory(), folder);
                m_draft->setProperty("text", "stale destination");
                QVERIFY(QMetaObject::invokeMethod(composer, "send", Qt::DirectConnection));
                QVERIFY(client.sending());
            }
        });
        QTRY_VERIFY(submitted && !client.turnActive());
        QVERIFY(client.turnError().contains("not sent"));
        QCOMPARE(client.account(), scenario == "turn-account-api-key" ? "API key" : "ChatGPT");
        if (scenario.startsWith("turn-account-"))
            QVERIFY(client.turnError().contains("account"));
        QCOMPARE(m_draft->property("text"), "stale destination");
        QVERIFY(client.protocolWarning().isEmpty());
        QCOMPARE(client.modelProvider(),
                 scenario == "turn-settings-provider" ? "new-provider" : "test-provider");
        QCOMPARE(client.modelName(), scenario == "turn-settings-model" ? "new-model" : "test-model-1");
        QCOMPARE(client.workingDirectory(), scenario == "turn-settings-cwd" ? m_folder : folder);
        QCOMPARE(client.messages()->rowCount(), 2);
        QTest::keyClick(m_window, Qt::Key_Return);
        QTRY_VERIFY(client.canSend());
        QCOMPARE(body(3), "Reply 2\nstale destination");
        QVERIFY(m_draft->property("text").toString().isEmpty());
    }

    void schemaReplay() { replay("turn-replay"); }
    void compatibilityReplay() { replay("turn-future"); }

private:
    void replay(const QByteArray &scenario)
    {
        using enum relay::ItemKind;
        const bool future = scenario == "turn-future";
        open(scenario);
        QVERIFY(m_client->sendMessage("example"));
        QTRY_VERIFY(m_client->canSend());
        QCOMPARE(body(0), "example");
        QCOMPARE(body(1), "Reply 1\nexample");
        QVERIFY(m_client->approvalDeclined());
        QVERIFY(m_client->protocolWarning().isEmpty());
        const auto *model = qobject_cast<MessageModel *>(m_client->messages());
        QVERIFY(model);
        QCOMPARE(model->rowCount(), 2);
        QCOMPARE(model->turns().size(), 1);
        const auto &turn = model->turns().first();
        QCOMPARE(turn.source.connection.generation, m_client->generation());
        QCOMPARE(turn.source.threadId, "chat-1");
        QCOMPARE(turn.id, "turn-1");
        QCOMPARE(turn.status, relay::TurnStatus::Completed);
        QList<relay::ItemKind> expected{User, Command, Tool, Agent};
        if (future)
            expected.insert(3, Unknown);
        QList<relay::ItemKind> kinds;
        for (const auto &info : turn.items) {
            QVERIFY(info.revision > 0 && !info.id.isEmpty());
            kinds.append(info.kind);
        }
        QCOMPARE(kinds, expected);
        QCOMPARE(turn.items.at(1).status, relay::ItemStatus::Declined);
        QCOMPARE(turn.items.first().id, "prompt");
        QCOMPARE(turn.items.last().id, "reply");
        const auto &entries = m_client->diagnostics().entries;
        QCOMPARE(std::ranges::count(entries, relay::Diagnostic::UnknownItem,
                                    &relay::Diagnostics::Entry::code), future ? 1 : 0);
        if (future)
            return;
        // Follow the synthetic full snapshot with the recorded CLI summary.
        QVERIFY(m_client->sendMessage("again"));
        QTRY_VERIFY(m_client->canSend());
        QCOMPARE(model->turns().size(), 2);
        const auto &next = model->turns().last();
        QCOMPARE(next.id, "turn-2");
        QCOMPARE(next.items.size(), 2);
        QCOMPARE(next.items.first().id, "prompt");
        QCOMPARE(next.items.last().id, "reply");
        QCOMPARE(body(1), "Reply 1\nexample");
        QCOMPARE(body(3), "Reply 2\nagain");
    }

private slots:
    void twoTurns()
    {
        open("turn-chat");
        auto &client = *m_client;
        auto *model = client.messages();
        QAbstractItemModelTester tester(model, QAbstractItemModelTester::FailureReportingMode::QtTest);
        QSignalSpy accepted(&client, &CodexConnection::messageAccepted);
        QVERIFY(!client.sendMessage(" \t\n"));
        QVERIFY(!client.sendMessage(QString(client.maxMessageLength() + 1, 'x')));
        QVERIFY(!client.turnActive());
        const QString prompt = QStringLiteral("  你好\nRelay 🪴  ");
        QVERIFY(client.sendMessage(prompt));
        QVERIFY(client.sending() && client.turnActive());
        QVERIFY(!client.sendMessage("duplicate"));
        client.startThread(m_folder);
        QVERIFY(!client.startingThread());
        QTRY_VERIFY(!client.turnActive());
        QCOMPARE(accepted.size(), 1);
        QVERIFY(client.canSend());
        QCOMPARE(model->rowCount(), 2);
        QCOMPARE(model->index(0, 0).data(MessageModel::FromUser), true);
        QCOMPARE(model->index(1, 0).data(MessageModel::FromUser), false);
        QCOMPARE(body(0), prompt);
        QCOMPARE(body(1), "Reply 1\n" + prompt);

        QVERIFY(client.sendMessage("again"));
        QTRY_VERIFY(!client.turnActive());
        QCOMPARE(accepted.size(), 2);
        QCOMPARE(client.threadId(), "chat-1");
        QCOMPARE(model->rowCount(), 4);
        QCOMPARE(body(1), "Reply 1\n" + prompt);
        QCOMPARE(body(2), "again");
        QCOMPARE(body(3), "Reply 2\nagain");
        QVERIFY(client.protocolWarning().isEmpty() && client.turnError().isEmpty());
        client.startThread(m_folder + "/missing");
        QTRY_VERIFY(!client.startingThread());
        QCOMPARE(model->rowCount(), 4);
        client.startThread(m_folder);
        QTRY_COMPARE(client.threadId(), "chat-2");
        QCOMPARE(model->rowCount(), 0);
    }

    void finalCorrections_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<int>("history");
        QTest::addColumn<int>("length");
        // Including the live turn, fill 4,170,025 code units or exactly 8,192 rows.
        QTest::newRow("near text limit") << QByteArray("turn-swap-text") << 7 << 524288;
        QTest::newRow("at row limit") << QByteArray("turn-swap-rows") << 4094 << 1;
        QTest::newRow("missing first item") << QByteArray("turn-reorder") << 0 << 0;
    }

    void finalCorrections()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(int, history);
        QFETCH(int, length);
        open(scenario);
        auto *model = qobject_cast<MessageModel *>(m_client->messages());
        QVERIFY(model);
        for (int i = 0; i < history; ++i) {
            model->beginTurn("q");
            model->updateReplies({{"old", QString(length, 'y')}});
        }
        const auto prompt = model->rowCount();
        const bool reorder = scenario == "turn-reorder";
        const auto large = relay::test::correctionText(scenario);
        const int blocks = int((large.size() + 2047) / 2048);
        const int finalCount = prompt + 2 + blocks;
        QVERIFY(m_client->sendMessage("?"));
        QTRY_COMPARE(model->rowCount(), reorder ? finalCount - 1 : finalCount);
        QCOMPARE(body(prompt + 1), reorder ? large.left(2048) : QString("a"));
        QVERIFY(!model->historyTrimmed());
        QFile marker(QDir(m_folder).filePath(scenario));
        QVERIFY(marker.open(QIODevice::WriteOnly));
        marker.close();
        QTRY_VERIFY(m_client->canSend());
        QVERIFY(!model->historyTrimmed());
        QCOMPARE(model->rowCount(), finalCount);
        QCOMPARE(body(prompt), "?");
        QCOMPARE(body(reorder ? prompt + 1 : finalCount - 1), reorder ? "a" : "b");
        const int firstBlock = prompt + (reorder ? 2 : 1);
        QString reply;
        for (int i = 0; i < blocks; ++i)
            reply += body(firstBlock + i);
        QCOMPARE(reply, large);
    }

    void streamedBlocks()
    {
        QVERIFY(openWindow("turn-stream"));
        QTest::keyClick(m_window, Qt::Key_S);
        QTest::keyClick(m_window, Qt::Key_Return);
        QVERIFY(m_client->turnActive());
        QTRY_VERIFY(m_client->canSend());
        QTRY_VERIFY(m_timeline->property("atYEnd").toBool());
        auto *model = m_client->messages();
        QString reply;
        for (int i = 1; i < model->rowCount(); ++i) {
            QCOMPARE(model->index(i, 0).data(MessageModel::Continuation).toBool(), i > 1);
            QCOMPARE(model->index(i, 0).data(MessageModel::HasMore).toBool(), i < model->rowCount() - 1);
            reply += body(i);
        }
        QCOMPARE(reply, "partial" + QStringLiteral("0123456789abcde\n").repeated(128 * 12));
    }

    void waitingForCompletion()
    {
        open("turn-hold");
        auto &client = *m_client;
        QVERIFY(client.sendMessage("first"));
        QTRY_COMPARE(body(1), "partial");
        QVERIFY(!client.sending() && client.turnActive());
        QVERIFY(!client.sendMessage("duplicate"));
        client.startThread(m_folder);
        QVERIFY(!client.startingThread());
        QCOMPARE(client.threadId(), "chat-1");
        QCOMPARE(client.messages()->rowCount(), 2);
        client.retry();
        QVERIFY(!client.turnActive() && !client.canSend());
        QTRY_VERIFY(client.connected());
        QVERIFY(client.threadId().isEmpty());
        QCOMPARE(body(1), "partial");
    }

    void rejection()
    {
        open("turn-reject");
        QSignalSpy accepted(m_client.get(), &CodexConnection::messageAccepted);
        QVERIFY(m_client->sendMessage("draft"));
        QTRY_VERIFY(!m_client->turnActive());
        QVERIFY(m_client->turnError().contains("rejected"));
        QVERIFY(!m_client->turnError().contains("private"));
        QCOMPARE(m_client->messages()->rowCount(), 0);
        QVERIFY(accepted.isEmpty());
        QVERIFY(m_client->sendMessage("manual retry"));
        QTRY_VERIFY(!m_client->turnActive());
        QCOMPARE(accepted.size(), 1);
        QCOMPARE(body(0), "manual retry");
        QVERIFY(m_client->turnError().isEmpty());
    }

    void unconfirmed()
    {
        open("turn-timeout", 500);
        QSignalSpy accepted(m_client.get(), &CodexConnection::messageAccepted);
        QVERIFY(m_client->sendMessage("draft"));
        QTRY_VERIFY(!m_client->turnActive());
        QVERIFY(m_client->turnError().contains("not confirmed"));
        QVERIFY(!m_client->sendMessage("repeat"));
        QVERIFY(accepted.isEmpty());
        QVERIFY(m_client->connected());
        QCOMPARE(m_client->messages()->rowCount(), 0);
    }

    void chatLost_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::newRow("closed") << QByteArray("turn-close");
        QTest::newRow("disconnected") << QByteArray("turn-exit");
    }

    void chatLost()
    {
        QFETCH(QByteArray, scenario);
        open(scenario);
        QVERIFY(m_client->sendMessage("message"));
        QTRY_VERIFY(!m_client->turnActive());
        QVERIFY(!m_client->canSend());
        QCOMPARE(m_client->connected(), scenario == "turn-close");
        QCOMPARE(body(0), "message");
        QCOMPARE(body(1), "partial");
        QVERIFY(m_client->threadId().isEmpty());
        m_client->retry();
        QTRY_VERIFY(m_client->connected());
        QVERIFY(!m_client->turnActive() && !m_client->canSend());
        QCOMPARE(body(1), "partial");
    }

    void pastedSpacing()
    {
        if (QGuiApplication::platformName() != "offscreen")
            QSKIP("Only use the isolated offscreen clipboard");
        QVERIFY(openWindow("turn-chat"));
        const auto prompt = QStringLiteral("a\u00a0b \n\n\u00a0中文\t\n");
        QGuiApplication::clipboard()->setText(prompt);
        QTest::keySequence(m_window, QKeySequence::Paste);
        QTRY_COMPARE(m_draft->property("length").toInt(), prompt.size());
        QTest::keyClick(m_window, Qt::Key_Return);
        QTRY_VERIFY(m_client->canSend());
        QCOMPARE(body(0), prompt);
        QCOMPARE(body(1), "Reply 1\n" + prompt);
    }

    void inputMethod()
    {
        QVERIFY(openWindow("turn-chat"));
        auto *send = m_window->findChild<QQuickItem *>("send");
        QVERIFY(send);
        QSignalSpy accepted(m_client.get(), &CodexConnection::messageAccepted);
        QTest::keyClick(m_window, Qt::Key_A);
        QVERIFY(send->isEnabled());
        QInputMethodEvent compose("nihao", {});
        QCoreApplication::sendEvent(m_draft, &compose);
        QVERIFY(m_draft->property("inputMethodComposing").toBool());
        QVERIFY(!send->isEnabled());
        QTest::keyClick(m_window, Qt::Key_Return);
        QVERIFY(!m_client->turnActive());
        QInputMethodEvent commit;
        commit.setCommitString(QStringLiteral("你好"));
        QCoreApplication::sendEvent(m_draft, &commit);
        const auto prompt = QStringLiteral("a你好");
        QCOMPARE(m_draft->property("text").toString(), prompt);
        QVERIFY(accepted.isEmpty());
        QVERIFY(send->isEnabled());

        QTest::keyClick(m_window, Qt::Key_Return);
        QTRY_COMPARE(accepted.size(), 1);
        QTRY_VERIFY(!m_client->turnActive());
        QCOMPARE(body(0), prompt);
        QCOMPARE(body(1), "Reply 1\n" + prompt);
        QVERIFY(m_draft->property("text").toString().isEmpty());
        QVERIFY(m_draft->hasActiveFocus());
        QTRY_COMPARE(m_timeline->property("count").toInt(), 2);
    }
};

QTEST_MAIN(ChatTest)
#include "tst_chat.moc"
