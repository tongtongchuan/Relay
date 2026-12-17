#include "CodexTestUtils.h"
#include "AppServerRpc.h"
#include "CodexConnection.h"

#include <QCoreApplication>
#include <QDeadlineTimer>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QProcess>
#include <QRegularExpression>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTest>

#include <memory>

using relay::AppServerRpc;
using relay::CodexConnection;
using relay::test::outboundId;

class WorkspaceTest : public QObject
{
    Q_OBJECT

private:
    QTemporaryDir m_root;
    QString m_folder;
    QString m_peer;
    std::unique_ptr<CodexConnection> m_connection;

    void connectPeer(const QByteArray &scenario, int timeoutMs = 2000)
    {
        QVERIFY(qputenv("RELAY_TEST_SCENARIO", scenario));
        m_connection = std::make_unique<CodexConnection>(timeoutMs);
        m_connection->start(m_peer);
        QTRY_VERIFY(m_connection->connected());
    }

    void beginFolderSwitch()
    {
        m_connection->startThread(m_folder);
        QTRY_COMPARE(m_connection->threadId(), "chat-1");
        m_connection->startThread(m_folder + "/second");
    }

    static void invalidThreadIds()
    {
        QTest::addColumn<QJsonObject>("params");
        QTest::newRow("missing") << QJsonObject{};
        QTest::newRow("number") << QJsonObject{{"threadId", 42}};
        QTest::newRow("null") << QJsonObject{{"threadId", QJsonValue::Null}};
        QTest::newRow("whitespace") << QJsonObject{{"threadId", " \t "}};
        QTest::newRow("embedded NUL") << QJsonObject{{"threadId", QString("a") + QChar::Null + "b"}};
        QTest::newRow("too long") << QJsonObject{{"threadId", QString(1025, 'x')}};
    }

    static void checkInvalidThreadId(const QString &method)
    {
        QFETCH(QJsonObject, params);
        AppServerRpc rpc;
        QSignalSpy malformed(&rpc, &AppServerRpc::invalidMessage);
        QSignalSpy notices(&rpc, &AppServerRpc::notification);
        rpc.receive({{"method", method}, {"params", params}});
        QCOMPARE(malformed.size(), 1);
        QVERIFY(notices.isEmpty());
    }

    static QJsonObject approvalRequest(const QJsonValue &id)
    {
        return {{"id", id}, {"method", "item/fileChange/requestApproval"}};
    }

    static QJsonObject resolvedRequest(const QJsonValue &id, QJsonObject params = {{"threadId", "chat"}})
    {
        params.insert("requestId", id);
        return {{"method", "serverRequest/resolved"}, {"params", params}};
    }

private slots:
    void initTestCase()
    {
        m_peer = QStandardPaths::findExecutable("relay_codex_peer",
                                                {QCoreApplication::applicationDirPath()});
        QVERIFY(!m_peer.isEmpty());
        QVERIFY(m_root.isValid());
        m_folder = m_root.filePath(QStringLiteral("中文 folder #1 %20"));
        QVERIFY(QDir().mkpath(m_folder + "/second"));
        QVERIFY(qputenv("RELAY_TEST_FOLDER", m_folder.toLocal8Bit()));
    }

    void init()
    {
        QTest::failOnWarning(QRegularExpression(".*"));
        relay::test::clearPeerEnvironment();
    }

    void cleanup()
    {
        if (m_connection) {
            QSignalSpy stopped(m_connection.get(), &CodexConnection::stopped);
            m_connection->shutdown();
            QTRY_COMPARE(stopped.size(), 1);
            m_connection.reset();
        }
    }

    void startThread()
    {
        CodexConnection offline;
        QVERIFY(offline.metaObject()->indexOfMethod("startThread(QString)") < 0);
        offline.startThread(m_folder);
        QVERIFY(!offline.startingThread());

        connectPeer("thread-open");
        auto &client = *m_connection;
        client.startThread(m_folder);
        QVERIFY(client.startingThread());
        client.startThread(m_folder);
        QVERIFY(client.workingDirectory().isEmpty());
        QTRY_VERIFY(!client.startingThread());
        QVERIFY(client.connected());
        QVERIFY(client.threadError().isEmpty());
        QCOMPARE(client.threadId(), "chat-1");
        QCOMPARE(client.modelProvider(), "test-provider");
        QCOMPARE(client.modelName(), "test-model-1");
        QCOMPARE(client.workingDirectory(), m_folder + QStringLiteral("/实际 1"));
        QCOMPARE(client.projectName(), QStringLiteral("实际 1"));
        QVERIFY(!client.approvalDeclined());
        client.retry();
        QVERIFY(client.workingDirectory().isEmpty());
        QVERIFY(client.threadId().isEmpty());
        QVERIFY(client.modelProvider().isEmpty());
        QVERIFY(client.modelName().isEmpty());
        QTRY_VERIFY(client.connected());
        QVERIFY(!client.startingThread());
        QVERIFY(client.workingDirectory().isEmpty());
    }

    void ignoresInheritedPeerPaths()
    {
        const auto log = m_root.filePath("inherited.log");
        auto env = QProcessEnvironment::systemEnvironment();
        env.insert("RELAY_TEST_READ_LOG", log);
        env.insert("RELAY_TEST_PEER_LOCK", m_root.filePath("missing/peer.lock"));
        env.insert("RELAY_TEST_HOME", "relative");
        QProcess test;
        test.setProcessEnvironment(env);
        test.start(QCoreApplication::applicationFilePath(), {"startThread"});
        QVERIFY(test.waitForFinished(10000));
        QCOMPARE(test.exitStatus(), QProcess::NormalExit);
        QCOMPARE(test.exitCode(), 0);
        QVERIFY(!QFileInfo::exists(log));
    }

    void invalidSelection()
    {
        connectPeer("thread-open");
        auto &client = *m_connection;
        const QStringList badPaths{"", ".", ":/virtual", m_folder + "/missing", m_peer,
                                   m_folder + QChar::Null};
        for (const auto &path : badPaths) {
            client.startThread(path);
            QTRY_VERIFY(!client.startingThread());
            QVERIFY(client.connected());
            QVERIFY(client.threadError().contains("folder"));
            QVERIFY(client.workingDirectory().isEmpty());
        }
        client.startThread(m_folder);
        QTRY_COMPARE(client.threadId(), "chat-1");
        QVERIFY(client.threadError().isEmpty());
    }

    void recover_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        for (const auto *name : {"thread-reject", "thread-timeout", "thread-relative",
                                 "thread-resource", "thread-no-id", "thread-no-provider",
                                 "thread-close-early"})
            QTest::newRow(name) << QByteArray(name);
    }

    void recover()
    {
        QFETCH(QByteArray, scenario);
        connectPeer(scenario, 500);
        auto &client = *m_connection;
        QStringList ids;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            if (!client.threadId().isEmpty())
                ids.append(client.threadId());
        });
        client.startThread(m_folder);
        QTRY_VERIFY(!client.startingThread());
        QVERIFY(!client.threadError().isEmpty());
        QVERIFY(!client.threadError().contains("private"));
        QCOMPARE(client.threadError().contains("in time"), scenario == "thread-timeout");
        QVERIFY(client.connected());
        QVERIFY(client.error().isEmpty());
        QVERIFY(client.workingDirectory().isEmpty());
        QVERIFY(ids.isEmpty());
        client.startThread(m_folder);
        QVERIFY(client.threadError().isEmpty());
        QTRY_VERIFY(!client.startingThread());
        QCOMPARE(ids, QStringList{"chat-2"});
        QVERIFY(client.threadError().isEmpty());
        QCOMPARE(client.workingDirectory(), m_folder + QStringLiteral("/实际 2"));
    }

    void switchFolder_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<QString>("error");
        QTest::newRow("rejected") << QByteArray("thread-switch") << QString("couldn't start");
        QTest::newRow("closed before reply") << QByteArray("thread-switch-closed") << QString("closed");
        QTest::newRow("missing provider")
            << QByteArray("thread-switch-no-provider") << QString("incomplete");
        QTest::newRow("invalid cwd")
            << QByteArray("thread-switch-invalid-cwd") << QString("incomplete");
        QTest::newRow("incomplete with current ID")
            << QByteArray("thread-switch-incomplete-current") << QString("incomplete");
        QTest::newRow("incomplete with invalid ID")
            << QByteArray("thread-switch-incomplete-invalid") << QString("incomplete");
        QTest::newRow("incomplete with known closure")
            << QByteArray("thread-switch-incomplete-closed") << QString("closed");
        QTest::newRow("too many closures") << QByteArray("thread-switch-overflow") << QString("too many");
        QTest::newRow("overflow with current ID")
            << QByteArray("thread-switch-overflow-current") << QString("too many");
        QTest::newRow("overflow with invalid ID")
            << QByteArray("thread-switch-overflow-invalid") << QString("incomplete");
        QTest::newRow("overflow with known closure")
            << QByteArray("thread-switch-overflow-closed") << QString("closed");
    }

    void switchFolder()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(QString, error);
        connectPeer(scenario);
        auto &client = *m_connection;
        bool showedSecondThread = false;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            showedSecondThread |= client.threadId() == "chat-2";
        });
        beginFolderSwitch();
        QTRY_VERIFY(!client.startingThread());
        QVERIFY(!showedSecondThread);
        QVERIFY(client.connected());
        QVERIFY2(client.threadError().contains(error), qPrintable(client.threadError()));
        QCOMPARE(client.threadId(), "chat-1");
        QCOMPARE(client.workingDirectory(), m_folder + QStringLiteral("/实际 1"));
        // The peer checks cleanup of any abandoned chat before accepting this retry.
        client.startThread(m_folder + "/second");
        QTRY_VERIFY(!client.connected() || client.account() == "ChatGPT");
        QVERIFY(client.connected());
        QCOMPARE(client.threadId(), "chat-3");
        QCOMPARE(client.workingDirectory(), m_folder + QStringLiteral("/second/实际 3"));
        QVERIFY(client.threadError().isEmpty());
        QVERIFY(client.protocolWarning().isEmpty());
    }

    void unsubscribeWarnings_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<QStringList>("warnings");
        QTest::addColumn<QString>("finalThread");
        const QString unused = "unused chat";
        const QString previous = "previous chat";
        QTest::newRow("unused then previous")
            << QByteArray("thread-switch-overflow") << QStringList{unused, previous} << QString("chat-3");
        QTest::newRow("previous then unused")
            << QByteArray("thread-switch-then-overflow") << QStringList{previous, unused} << QString("chat-2");
        QTest::newRow("unused twice")
            << QByteArray("thread-overflow-twice") << QStringList{unused} << QString("chat-1");
        QTest::newRow("previous twice")
            << QByteArray("thread-switch-twice") << QStringList{previous} << QString("chat-3");
    }

    void unsubscribeWarnings()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(QStringList, warnings);
        QFETCH(QString, finalThread);
        QVERIFY(qputenv("RELAY_TEST_UNSUBSCRIBE_RESULT", "{}"));
        connectPeer(scenario);
        auto &client = *m_connection;
        beginFolderSwitch();
        QTRY_VERIFY(!client.protocolWarning().isEmpty());
        QVERIFY(client.connected());
        QVERIFY(client.protocolWarning().contains(warnings.first()));
        const bool firstUnused = warnings.first() == "unused chat";
        QCOMPARE(client.threadError().contains("too many"), firstUnused);
        QCOMPARE(client.threadId(), firstUnused ? "chat-1" : "chat-2");
        QCOMPARE(client.workingDirectory(), firstUnused ? m_folder + QStringLiteral("/实际 1")
                                                       : m_folder + QStringLiteral("/second/实际 2"));

        client.startThread(m_folder + "/second");
        QTRY_COMPARE(client.account(), "ChatGPT");
        QVERIFY(client.connected());
        QCOMPARE(client.threadId(), finalThread);
        QCOMPARE(client.threadError().contains("too many"), finalThread != "chat-3");
        const auto lines = client.protocolWarning().split('\n');
        QCOMPARE(lines.size(), warnings.size());
        for (qsizetype i = 0; i < lines.size(); ++i)
            QVERIFY2(lines.at(i).contains(warnings.at(i)), qPrintable(lines.at(i)));
    }

    void bothThreadsClosedDuringSwitch()
    {
        connectPeer("thread-switch-both-closed");
        auto &client = *m_connection;
        beginFolderSwitch();
        QTRY_VERIFY(!client.startingThread());
        QVERIFY(client.connected());
        QVERIFY(client.threadId().isEmpty());
        QVERIFY(client.workingDirectory().isEmpty());
        QVERIFY(client.threadError().contains("closed"));
        client.startThread(m_folder + "/second");
        QTRY_COMPARE(client.account(), "ChatGPT");
        QCOMPARE(client.threadId(), "chat-3");
        QVERIFY(client.threadError().isEmpty());
    }

    void unsubscribeStatus_data()
    {
        QTest::addColumn<QJsonObject>("result");
        QTest::addColumn<bool>("warning");
        for (const auto *status : {"unsubscribed", "notSubscribed", "notLoaded"})
            QTest::newRow(status) << QJsonObject{{"status", status}} << false;
        QTest::newRow("missing") << QJsonObject{} << true;
        QTest::newRow("wrong type") << QJsonObject{{"status", 42}} << true;
        QTest::newRow("unknown") << QJsonObject{{"status", "unconfirmed"}} << true;
    }

    void unsubscribeStatus()
    {
        QFETCH(QJsonObject, result);
        QFETCH(bool, warning);
        const auto reply = QJsonDocument(result).toJson(QJsonDocument::Compact);
        QVERIFY(qputenv("RELAY_TEST_UNSUBSCRIBE_RESULT", reply));
        connectPeer("thread-unsubscribe");
        auto &client = *m_connection;
        beginFolderSwitch();
        // The account update follows the unsubscribe reply and closure of chat-1.
        QTRY_COMPARE(client.account(), "ChatGPT");
        QVERIFY(client.connected());
        QCOMPARE(client.threadId(), "chat-2");
        QCOMPARE(client.workingDirectory(), m_folder + QStringLiteral("/second/实际 2"));
        QVERIFY(client.threadError().isEmpty());
        QCOMPARE(!client.protocolWarning().isEmpty(), warning);
        if (warning) {
            QVERIFY(client.protocolWarning().contains("previous chat"));
            QVERIFY(!client.protocolWarning().contains("unconfirmed"));
        }
    }

    void closedThread()
    {
        connectPeer("thread-close");
        auto &client = *m_connection;
        client.startThread(m_folder);
        QTRY_VERIFY(client.threadError().contains("closed"));
        QVERIFY(client.connected());
        QVERIFY(client.protocolWarning().isEmpty());
        QVERIFY(client.threadId().isEmpty());
        QVERIFY(client.workingDirectory().isEmpty());
    }

    void invalidCloseKeepsThread()
    {
        connectPeer("thread-close-invalid");
        auto &client = *m_connection;
        client.startThread(m_folder);
        QTRY_VERIFY(!client.protocolWarning().isEmpty());
        QVERIFY(client.connected());
        QCOMPARE(client.threadId(), "chat-1");
        QCOMPARE(client.workingDirectory(), m_folder + QStringLiteral("/实际 1"));
        QVERIFY(client.threadError().isEmpty());
    }

    void invalidCloseId_data() { invalidThreadIds(); }
    void invalidCloseId() { checkInvalidThreadId("thread/closed"); }

    void invalidSettingsId_data() { invalidThreadIds(); }
    void invalidSettingsId() { checkInvalidThreadId("thread/settings/updated"); }

    void serverExit()
    {
        connectPeer("thread-exit");
        auto &client = *m_connection;
        client.startThread(m_folder);
        QTRY_VERIFY(!client.connected());
        QVERIFY(!client.startingThread());
        QVERIFY(!client.error().isEmpty());
        QVERIFY(client.workingDirectory().isEmpty());
    }

    void reconnectDuringStart()
    {
        connectPeer("thread-timeout");
        auto &client = *m_connection;
        client.startThread(m_folder);
        QVERIFY(client.startingThread());
        QVERIFY(qputenv("RELAY_TEST_SCENARIO", "thread-open"));
        client.retry();
        QTRY_VERIFY(client.connected());
        QVERIFY(!client.startingThread());
        QVERIFY(client.workingDirectory().isEmpty());
        client.startThread(m_folder);
        QTRY_VERIFY(!client.startingThread());
        QCOMPARE(client.threadId(), "chat-1");
        QVERIFY(client.threadError().isEmpty());
    }

    void approvalDuringStart()
    {
        connectPeer("thread-approval");
        auto &client = *m_connection;
        bool busy = false;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            if (client.approvalDeclined() && client.threadId().isEmpty())
                busy = client.startingThread();
        });
        client.startThread(m_folder);
        QTRY_COMPARE(client.threadId(), "chat-1");
        QVERIFY(busy);
        QVERIFY(client.approvalDeclined());
        QVERIFY(client.protocolWarning().isEmpty());
        QVERIFY(client.threadError().isEmpty());
        client.dismissApprovalNotice();
        QTRY_VERIFY(!client.approvalDeclined());
        client.retry();
        QTRY_VERIFY(client.connected());
        QVERIFY(!client.approvalDeclined());
        client.startThread(m_folder);
        QTRY_VERIFY(client.approvalDeclined());
    }

    void approvalWriteFailure_data()
    {
        QTest::addColumn<QByteArray>("scenario");
        QTest::addColumn<bool>("staleDismiss");
        QTest::addColumn<QString>("error");
        QTest::newRow("write failure")
            << QByteArray("thread-approval-write-failure") << false << QString("not sent");
        QTest::newRow("dismiss previous notice")
            << QByteArray("thread-approval-stale-dismiss") << true << QString("not sent");
        QTest::newRow("limit after resolutions")
            << QByteArray("thread-approval-limit") << false << QString("limit of 4096 approval IDs");
    }

    void approvalWriteFailure()
    {
        QFETCH(QByteArray, scenario);
        QFETCH(bool, staleDismiss);
        QFETCH(QString, error);
        connectPeer(scenario);
        auto &client = *m_connection;
        bool dismissed = false;
        QObject observer;
        connect(&client, &CodexConnection::changed, &observer, [&] {
            if (client.approvalDeclined() && !dismissed) {
                dismissed = true;
                client.dismissApprovalNotice();
            }
        });
        QFile report(QDir(m_folder).filePath(scenario + "-bytes"));
        client.startThread(m_folder);
        if (staleDismiss) {
            // Hold GUI events until the worker has closed the pipe after the
            // failed write. The first queued notice still says "declined".
            QDeadlineTimer deadline(3000);
            while (!report.exists() && !deadline.hasExpired())
                QTest::qSleep(5);
            QVERIFY(report.exists());
        }
        QTRY_VERIFY(!client.connected() && !client.connecting());
        QVERIFY(report.open(QIODevice::ReadOnly));
        QCOMPARE(report.readAll(), "0");
        QCOMPARE(dismissed, staleDismiss);
        QVERIFY(client.approvalNotSent());
        QVERIFY2(client.error().contains(error), qPrintable(client.error()));
        QVERIFY(!client.error().contains("private"));
        client.dismissApprovalNotice();
        QTRY_VERIFY(!client.approvalNotSent());
        QVERIFY(!client.error().isEmpty());
        client.retry();
        QTRY_VERIFY(client.connected());
        QVERIFY(client.error().isEmpty());
        QVERIFY(!client.approvalDeclined());
        QVERIFY(!client.approvalNotSent());
    }

    void approvalReplay_data()
    {
        QTest::addColumn<bool>("resolved");
        QTest::newRow("answered") << false;
        QTest::newRow("answered then resolved") << true;
    }

    void approvalReplay()
    {
        QFETCH(bool, resolved);
        AppServerRpc rpc;
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        for (int id = 1; id <= 512; ++id)
            rpc.receive(approvalRequest(id));
        if (resolved)
            rpc.receive(resolvedRequest(1));
        rpc.receive(approvalRequest(513));
        QCOMPARE(outbound.size(), 513);
        QCOMPARE(outboundId(outbound, 512), 513);
        rpc.receive(approvalRequest(1));
        QCOMPARE(outbound.size(), 513);
        rpc.receive(approvalRequest(2));
        QCOMPARE(outbound.size(), 513);
    }

    void approvalLimit_data()
    {
        QTest::addColumn<bool>("resolution");
        QTest::newRow("new approval") << false;
        QTest::newRow("new resolution") << true;
    }

    void approvalLimit()
    {
        QFETCH(bool, resolution);
        AppServerRpc rpc;
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        QSignalSpy exhausted(&rpc, &AppServerRpc::approvalLimitReached);
        constexpr int limit = AppServerRpc::MaxClosedApprovals;
        for (int id = 1; id <= limit; ++id)
            rpc.receive(approvalRequest(id));
        QCOMPARE(outbound.size(), limit);
        QCOMPARE(outboundId(outbound, limit - 1), limit);
        outbound.clear();

        rpc.receive(resolvedRequest(1));
        rpc.receive(approvalRequest(1));
        rpc.receive(approvalRequest(limit));
        QCOMPARE(outbound.size(), 0);
        QCOMPARE(exhausted.size(), 0);
        rpc.receive(resolution ? resolvedRequest(limit + 1) : approvalRequest(limit + 1));
        QCOMPARE(exhausted.size(), 1);
        rpc.receive(approvalRequest(1));
        QCOMPARE(outbound.size(), 0);
        QCOMPARE(exhausted.size(), 1);

        rpc.reset();
        rpc.receive(approvalRequest(1));
        QCOMPARE(outbound.size(), 1);
        QCOMPARE(outboundId(outbound), 1);
    }

    void approvalCacheReleasesMessage()
    {
        AppServerRpc rpc;
        QJsonObject request{{"id", "small-id"}, {"method", "item/commandExecution/requestApproval"},
                            {"params", QJsonObject{{"command", QString(512 * 1024, 'x')}}}};
        // Leave unused space so Qt compacts the string storage on a copy-on-write
        // detach. A mutable iterator must not detach the request after receive().
        request.insert("padding", QString(1024, 'x'));
        request.remove("padding");
        const auto *storage = request.value("id").toStringView().data();
        rpc.receive(request);
        QCOMPARE(request.find("id").value().toStringView().data(), storage);
    }

    void longApprovalIds_data()
    {
        QTest::addColumn<int>("length");
        QTest::addColumn<bool>("resolved");
        QTest::newRow("duplicate 32704") << 32704 << false;
        QTest::newRow("duplicate 32705") << 32705 << false;
        QTest::newRow("resolved 32704") << 32704 << true;
        QTest::newRow("resolved 32705") << 32705 << true;
    }

    void longApprovalIds()
    {
        QFETCH(int, length);
        QFETCH(bool, resolved);
        AppServerRpc rpc;
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        const QString id(length, 'x');
        const auto request = approvalRequest(id);
        if (resolved)
            rpc.receive(resolvedRequest(id));
        rpc.receive(request);
        rpc.receive(request);
        QCOMPARE(outbound.size(), resolved ? 0 : 1);
        if (!resolved)
            QCOMPARE(outboundId(outbound).toString(), id);
    }

    void distinctApprovalIds()
    {
        AppServerRpc rpc;
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        const QString prefix(32704, 'x');
        const QJsonArray ids{7, "7", QStringLiteral("\ufeff7"), prefix + 'a', prefix + 'b',
                             Q_INT64_C(9007199254740992), Q_INT64_C(9007199254740993)};
        for (const auto id : ids)
            rpc.receiveLine(QJsonDocument(approvalRequest(id)).toJson(QJsonDocument::Compact));
        QCOMPARE(outbound.size(), ids.size());
        for (qsizetype i = 0; i < ids.size(); ++i)
            QCOMPARE(outboundId(outbound, i), ids.at(i));
    }

    void invalidResolutionThread_data()
    {
        invalidThreadIds();
    }

    void invalidResolutionThread()
    {
        QFETCH(QJsonObject, params);
        AppServerRpc rpc;
        QSignalSpy malformed(&rpc, &AppServerRpc::invalidMessage);
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        rpc.receive(resolvedRequest("pending", params));
        rpc.receive(approvalRequest("pending"));
        QCOMPARE(malformed.size(), 1);
        QCOMPARE(outbound.size(), 1);
        QCOMPARE(outboundId(outbound), "pending");
    }

    void invalidResolutionCannotSuppressApproval()
    {
        AppServerRpc rpc;
        QSignalSpy malformed(&rpc, &AppServerRpc::invalidMessage);
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        rpc.receiveLine(R"({"method":"serverRequest/resolved","params":{"threadId":"t","requestId":1.0000000000000001}})");
        rpc.receiveLine(R"({"method":"serverRequest/resolved","params":{"requestId":1}})");
        rpc.receiveLine(R"({"method":"item/fileChange/requestApproval","id":1,"params":{"threadId":"t"}})");
        QCOMPARE(malformed.size(), 2);
        QCOMPARE(outbound.size(), 1);
        const auto reply = outbound.first().first().toJsonObject();
        QCOMPARE(reply.value("id"), QJsonValue(1));
        QCOMPARE(reply.value("result").toObject().value("decision"), "decline");
    }

    void denial_data()
    {
        QTest::addColumn<QString>("method");
        QTest::addColumn<QJsonObject>("params");
        QTest::addColumn<QJsonObject>("expected");
        const QJsonObject decline{{"decision", "decline"}};
        const QJsonObject abort{{"decision", "abort"}};
        const QString command = "item/commandExecution/requestApproval";
        QTest::newRow("command") << command << QJsonObject{} << decline;
        QTest::newRow("file") << QString("item/fileChange/requestApproval") << QJsonObject{} << decline;
        QTest::newRow("permissions") << QString("item/permissions/requestApproval") << QJsonObject{}
                                    << QJsonObject{{"permissions", QJsonObject{}}, {"scope", "turn"}};
        QTest::newRow("cancel only")
            << command << QJsonObject{{"availableDecisions", QJsonArray{"accept", "cancel"}}}
            << QJsonObject{{"decision", "cancel"}};
        QTest::newRow("no safe choice")
            << command << QJsonObject{{"availableDecisions", QJsonArray{"accept"}}} << QJsonObject{};
        QTest::newRow("legacy patch") << QString("applyPatchApproval") << QJsonObject{} << abort;
        QTest::newRow("legacy exec") << QString("execCommandApproval") << QJsonObject{} << abort;
        QTest::newRow("elicitation") << QString("mcpServer/elicitation/request") << QJsonObject{}
                                    << QJsonObject{{"action", "decline"}};
        QTest::newRow("unknown") << QString("item/future/requestApproval") << QJsonObject{}
                                << QJsonObject{};
    }

    void denial()
    {
        QFETCH(QString, method);
        QFETCH(QJsonObject, params);
        QFETCH(QJsonObject, expected);
        AppServerRpc rpc;
        QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
        params["threadId"] = "thread";
        params["turnId"] = "turn";
        params["itemId"] = "item";
        const QJsonObject request{{"id", "7"}, {"method", method}, {"params", params}};
        rpc.receive(request);
        rpc.receive(request);
        QCOMPARE(outbound.size(), 1);
        const auto origin = outbound.first().at(1).value<std::optional<relay::ApprovalOrigin>>();
        QVERIFY(origin);
        QCOMPARE(origin->threadId, "thread");
        QCOMPARE(origin->turnId, "turn");
        QCOMPARE(origin->itemId, "item");
        const auto reply = outbound.first().first().toJsonObject();
        QCOMPARE(reply.value("id"), QJsonValue("7"));
        QCOMPARE(reply.size(), 2);
        if (expected.isEmpty())
            QCOMPARE(reply.value("error").toObject().value("code").toInt(), -32601);
        else
            QCOMPARE(reply.value("result").toObject(), expected);
        rpc.receive(resolvedRequest(7));
        rpc.receive({{"id", 7}, {"method", method}, {"params", params}});
        QCOMPARE(outbound.size(), 1);
        rpc.reset();
        rpc.receive(request);
        QCOMPARE(outbound.size(), 2);
        QVERIFY(outbound.last().at(1).value<std::optional<relay::ApprovalOrigin>>());
    }
};

QTEST_GUILESS_MAIN(WorkspaceTest)
#include "tst_workspace.moc"
