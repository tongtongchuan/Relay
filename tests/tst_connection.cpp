#include "CodexTestUtils.h"
#include "AppServerRpc.h"
#include "CodexConnection.h"

#include <QCoreApplication>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QLockFile>
#include <QProcess>
#include <QRegularExpression>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTemporaryFile>
#include <QTest>
#include <QTimer>
#include <QTranslator>

#include <limits>
#include <memory>

using relay::AppServerRpc;
using relay::CodexConnection;
using relay::test::outboundId;

class ConnectionTest : public QObject
{
    Q_OBJECT

private slots:
    void initTestCase();
    void init();
    void interleavedMessages();
    void resetDiscardsPendingRequests();
    void automaticDiscoveryAndReconnect();
    void manualSelectionAndRecovery();
    void supersededConnection();
    void strictDecoding();
    void malformedEnvelopes();
    void malformedErrorKeepsDeadline();
    void unknownPeerScenario();
    void accountStatus_data();
    void accountStatus();
    void homeBeforeAccount();
    void recoverAfterBadLine_data();
    void recoverAfterBadLine();
    void rejectionReasonsSurviveExit();
    void translatedWarnings();
    void largeNotification();
    void startupFailure_data();
    void startupFailure();
    void closeBeforeStartup();
    void closeDuringProbe();
    void closeUnresponsiveServer();
    void destroyActiveConnection();

private:
    QTemporaryDir m_bin;
    QString m_auto;
    QString m_peer;
};

void ConnectionTest::initTestCase()
{
    m_peer =
        QStandardPaths::findExecutable("relay_codex_peer", {QCoreApplication::applicationDirPath()});
    QVERIFY(!m_peer.isEmpty());
    QVERIFY(m_bin.isValid());
#ifdef Q_OS_WIN
    m_auto = m_bin.filePath("codex.exe");
#else
    m_auto = m_bin.filePath("codex");
#endif
    QVERIFY(QFile::copy(m_peer, m_auto));
    const auto path = m_bin.path() + QDir::listSeparator() + qEnvironmentVariable("PATH");
    QVERIFY(qputenv("PATH", path.toLocal8Bit()));
    QCOMPARE(QStandardPaths::findExecutable("codex"), m_auto);
}

void ConnectionTest::init()
{
    QTest::failOnWarning(QRegularExpression(".*"));
    relay::test::clearPeerEnvironment();
}

void ConnectionTest::interleavedMessages()
{
    AppServerRpc rpc;
    QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
    QSignalSpy notices(&rpc, &AppServerRpc::notification);
    QSignalSpy errors(&rpc, &AppServerRpc::failed);
    QStringList replies;
    for (const auto &method : QStringList{"one", "two"}) {
        rpc.request(method, {}, 1000, [&, method](const QJsonObject &result) {
            replies.append(method + result.value("text").toString());
        });
    }
    QCOMPARE(outbound.size(), 2);
    const auto first = outboundId(outbound);
    const auto second = outboundId(outbound, 1);
    QVERIFY(first != second);
    rpc.receive({{"method", "notice"}, {"params", QJsonObject{{"value", 7}}}});
    QCOMPARE(notices.size(), 1);
    QCOMPARE(notices.first()[1].toJsonObject().value("value").toInt(), 7);
    rpc.receive({{"id", first}, {"method", "reverse"}});
    rpc.receive({{"id", "abc"}, {"method", "reverse"}});
    QCOMPARE(outbound.size(), 4);
    QCOMPARE(outboundId(outbound, 2), first);
    const auto refusal = outbound[3].first().toJsonObject();
    QCOMPARE(refusal.value("id").toString(), "abc");
    QCOMPARE(refusal.value("error").toObject().value("code").toInt(), -32601);
    rpc.receive({{"id", -123}, {"result", QJsonObject{}}});
    QVERIFY(replies.isEmpty());
    rpc.receive({{"id", second}, {"result", QJsonObject{{"text", "B"}}}});
    rpc.receive({{"id", second}, {"error", QJsonObject{}}});
    rpc.receive({{"id", first}, {"result", QJsonObject{{"text", "A"}}}});
    QCOMPARE(replies, (QStringList{"twoB", "oneA"}));
    QVERIFY(errors.isEmpty());
}

void ConnectionTest::resetDiscardsPendingRequests()
{
    AppServerRpc rpc;
    QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
    QSignalSpy errors(&rpc, &AppServerRpc::failed);
    auto unexpected = [](const QJsonObject &) {
        QFAIL("Unexpected reply");
    };
    rpc.request("old", {}, 0, unexpected);
    rpc.reset();
    rpc.request("new", {}, 20, unexpected);
    QCOMPARE(outbound.size(), 2);
    const auto oldId = outboundId(outbound);
    rpc.receive({{"id", oldId}, {"result", QJsonObject{}}});
    QTRY_COMPARE(errors.size(), 1);
    QVERIFY(errors.first().first().toString().contains("new"));
    const auto newId = outboundId(outbound, 1);
    rpc.receive({{"id", newId}, {"result", QJsonObject{}}});
}

void ConnectionTest::automaticDiscoveryAndReconnect()
{
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.start();
    QVERIFY(connection.connecting());
    QTRY_VERIFY(connection.connected());
    QVERIFY(connection.automatic());
    QCOMPARE(connection.executable(), m_auto);
    QCOMPARE(connection.version(), "0.177.4");
    QCOMPARE(connection.codexHome(), QDir::temp().filePath(QStringLiteral("测试 data")));
    QCOMPARE(connection.account(), "Signed out");
    QVERIFY(connection.configWarning());
    QVERIFY(connection.error().isEmpty());

    qputenv("RELAY_TEST_SCENARIO", "no-auth");
    connection.retry();
    QVERIFY(!connection.connected());
    QTRY_VERIFY(connection.connected());
    QCOMPARE(connection.account(), "OpenAI sign-in not required");
    QVERIFY(stopped.isEmpty());
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
    QVERIFY(!connection.connected());
}

void ConnectionTest::manualSelectionAndRecovery()
{
    CodexConnection connection;
    QSignalSpy picker(&connection, &CodexConnection::chooseExecutable);
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    const auto *meta = connection.metaObject();
    QVERIFY(meta->indexOfMethod("start(QString)") < 0);
    QVERIFY(meta->indexOfMethod("selectExecutable(QUrl)") < 0);
    QVERIFY(meta->indexOfMethod("pathSelected(QString)") < 0);
    QVERIFY(QMetaObject::invokeMethod(&connection, "chooseExecutable"));
    QCOMPARE(picker.size(), 1);
    QCOMPARE(connection.generation(), 0);
    const auto missing = m_bin.filePath("missing");
    connection.start(missing);
    QVERIFY(!connection.automatic());
    QTRY_VERIFY(!connection.connecting());
    QVERIFY(!connection.error().isEmpty());
    QCOMPARE(connection.executable(), missing);
    const auto manual = m_bin.filePath(QStringLiteral("手动 ") + QFileInfo(m_peer).fileName());
    QVERIFY(QFile::copy(m_peer, manual));
    connection.start(manual);
    QTRY_VERIFY(connection.connected());
    QCOMPARE(connection.executable(), manual);
    QVERIFY(connection.error().isEmpty());
    connection.useAutomatic();
    QTRY_VERIFY(connection.connected());
    QCOMPARE(connection.executable(), m_auto);
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
}

void ConnectionTest::supersededConnection()
{
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    const auto missing = m_bin.filePath("missing");
    bool leaked = false;
    bool switched = false;
    connect(&connection, &CodexConnection::changed, this, [&] {
        if (switched) {
            if (connection.executable() != missing || !connection.codexHome().isEmpty()
                || connection.connected() || connection.configWarning() || connection.generation() != 3)
                leaked = true;
        } else if (connection.configWarning()) {
            connection.retry();
            switched = true;
            connection.start(missing);
        }
    });
    connection.start(m_peer);
    QTRY_VERIFY(!connection.error().isEmpty());
    QCOMPARE(connection.generation(), 3);
    QCOMPARE(connection.executable(), missing);
    QVERIFY(!leaked);
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
}

void ConnectionTest::strictDecoding()
{
    AppServerRpc rpc;
    QSignalSpy invalid(&rpc, &AppServerRpc::invalidJson);
    QSignalSpy malformed(&rpc, &AppServerRpc::invalidMessage);
    QSignalSpy messages(&rpc, &AppServerRpc::notification);
    const QList<QByteArray> broken{"broken", "[]", "{\"x\":\"\xff\"}", R"({"x":"\q"})",
                                   "{\"x\":\"a\tb\"}", R"({"x":1.})", R"({"id":1,"id":2})"};
    for (const auto &line : broken)
        rpc.receiveLine(line);
    QCOMPARE(invalid.size(), broken.size());
    rpc.receiveLine(R"({"id":9223372036854775808})");
    rpc.receiveLine(R"({"id":1,"error":{"code":-9223372036854775809,"message":"overflow"}})");
    rpc.receiveLine(R"({"\u0069d":10000000000000001E-16,"result":{}})");
    QCOMPARE(malformed.size(), 3);
    rpc.receiveLine(R"({"method":"notice","params":{"id":1.25,"text":"\u00e9",)"
                    R"("\ufefftext":"distinct","n":9223372036854775807}})");
    QCOMPARE(messages.size(), 1);
    const auto params = messages.first().at(1).toJsonObject();
    QCOMPARE(params.value("n").toInteger(), std::numeric_limits<qint64>::max());
    QCOMPARE(params.value("id").toDouble(), 1.25);
    QCOMPARE(params.value("text").toString(), QStringLiteral("é"));
    QCOMPARE(params.value(QStringLiteral("\ufefftext")).toString(), "distinct");
}

void ConnectionTest::malformedEnvelopes()
{
    AppServerRpc rpc;
    QSignalSpy notifications(&rpc, &AppServerRpc::notification);
    QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
    QSignalSpy rejected(&rpc, &AppServerRpc::invalidMessage);
    QSignalSpy errors(&rpc, &AppServerRpc::failed);
    int replies = 0;
    rpc.request("test", {}, 1000, [&](const QJsonObject &) { ++replies; });
    const auto id = outboundId(outbound);
    rpc.receive({});
    rpc.receive({{"method", ""}});
    rpc.receive({{"id", id}});
    rpc.receive({{"id", id}, {"result", 1}});
    rpc.receive({{"id", id}, {"error", "invalid"}});
    rpc.receive({{"id", id}, {"result", QJsonObject{}}, {"error", QJsonObject{}}});
    rpc.receive({{"id", id}, {"method", "both"}, {"result", QJsonObject{}}});
    rpc.receive({{"method", "account/updated"}, {"params", 42}});
    rpc.receive({{"method", "reverse"}, {"id", id}, {"params", "bad"}});
    rpc.receive({{"id", id}, {"error", QJsonObject{}}});
    rpc.receive({{"id", id}, {"error", QJsonObject{{"code", -1.1}, {"message", "bad"}}}});
    rpc.receive({{"id", id}, {"error", QJsonObject{{"code", "-1"}, {"message", "bad"}}}});
    rpc.receive({{"id", id}, {"error", QJsonObject{{"code", -1}, {"message", 42}}}});
    QCOMPARE(rejected.size(), 13);
    QVERIFY(notifications.isEmpty());
    QCOMPARE(outbound.size(), 1);
    QVERIFY(errors.isEmpty());
    QCOMPARE(replies, 0);
    rpc.receive({{"id", id}, {"result", QJsonObject{}}});
    QCOMPARE(replies, 1);
}

void ConnectionTest::malformedErrorKeepsDeadline()
{
    AppServerRpc rpc;
    QSignalSpy outbound(&rpc, &AppServerRpc::outbound);
    QSignalSpy failures(&rpc, &AppServerRpc::failed);
    QSignalSpy rejected(&rpc, &AppServerRpc::invalidMessage);
    rpc.request("initialize", {}, 0, [](const QJsonObject &) { QFAIL("Unexpected reply"); });
    const auto id = outboundId(outbound);
    rpc.receive({{"id", id}, {"error", QJsonObject{}}});
    QCOMPARE(rejected.size(), 1);
    QVERIFY(failures.isEmpty());
    QTRY_COMPARE(failures.size(), 1);
    QCOMPARE(failures.first().first().toString(), "initialize");
    QCOMPARE(failures.first().at(1).value<AppServerRpc::Failure>(), AppServerRpc::Failure::Timeout);
}

void ConnectionTest::unknownPeerScenario()
{
    for (const auto *name : {"plan-echo-chatgpt-befor", "unknown-scenario"}) {
        QVERIFY(qputenv("RELAY_TEST_SCENARIO", name));
        QProcess peer;
        peer.start(m_peer, {"--version"});
        QVERIFY(peer.waitForFinished(2000));
        QCOMPARE(peer.exitStatus(), QProcess::NormalExit);
        QVERIFY(peer.exitCode() != 0);
        QVERIFY(peer.readAllStandardError().contains(name));
    }
}

void ConnectionTest::accountStatus_data()
{
    QTest::addColumn<QByteArray>("scenario");
    QTest::addColumn<QStringList>("expected");
    const QStringList refreshed{"Signed out", "ChatGPT"};
    const QStringList changed{"Signed out", "ChatGPT", "API key"};
    const QStringList signedOut{"Signed out", "ChatGPT", "Signed out"};
    const QStringList chatgptExit{"ChatGPT", "ChatGPT", "Signed out"};
    const QStringList apiKeyExit{"API key", "API key", "Signed out"};
    const QStringList login{"Signed out", "Signed out", "ChatGPT"};
    QTest::newRow("after reply") << QByteArray("update") << refreshed;
    QTest::newRow("during read") << QByteArray("early-update") << refreshed;
    QTest::newRow("before every reply") << QByteArray("repeated-update") << refreshed;
    QTest::newRow("after every reply") << QByteArray("repeated-after") << refreshed;
    QTest::newRow("distinct updates") << QByteArray("mode-change") << changed;
    QTest::newRow("different mode during refresh") << QByteArray("during-refresh") << changed;
    QTest::newRow("missing to null during refresh") << QByteArray("sign-out-during") << signedOut;
    QTest::newRow("missing to null after refresh") << QByteArray("sign-out-after") << signedOut;
    QTest::newRow("plan only before refresh reply") << QByteArray("plan-before") << signedOut;
    QTest::newRow("plan only after refresh reply") << QByteArray("plan-after") << signedOut;
    QTest::newRow("plan only with queued mode") << QByteArray("plan-queued") << signedOut;
    QTest::newRow("ChatGPT echo before plan reply")
        << QByteArray("plan-echo-chatgpt-before") << chatgptExit;
    QTest::newRow("ChatGPT echo after plan reply")
        << QByteArray("plan-echo-chatgpt-after") << chatgptExit;
    QTest::newRow("API key echo before plan reply")
        << QByteArray("plan-echo-apikey-before") << apiKeyExit;
    QTest::newRow("API key echo after plan reply")
        << QByteArray("plan-echo-apikey-after") << apiKeyExit;
    QTest::newRow("login echo before plan reply") << QByteArray("plan-echo-login-before") << signedOut;
    QTest::newRow("login echo after plan reply") << QByteArray("plan-echo-login-after") << signedOut;
    QTest::newRow("sign-out echo before plan reply") << QByteArray("plan-echo-null-before") << login;
    QTest::newRow("sign-out echo after plan reply") << QByteArray("plan-echo-null-after") << login;
    QTest::newRow("sign-out echo before omitted account")
        << QByteArray("plan-echo-null-omitted-before") << login;
    QTest::newRow("sign-out echo after omitted account")
        << QByteArray("plan-echo-null-omitted-after") << login;
    QTest::newRow("duplicate null after replies")
        << QByteArray("repeat-null") << QStringList{"Signed out", "Signed out"};
    QTest::newRow("alternating before replies") << QByteArray("alternating") << changed;
    QTest::newRow("alternating after replies") << QByteArray("alternating-after") << changed;
    QTest::newRow("new burst after quiet period")
        << QByteArray("later-update") << (changed + QStringList{"Signed out"});
}

void ConnectionTest::accountStatus()
{
    QFETCH(QByteArray, scenario);
    QFETCH(QStringList, expected);
    qputenv("RELAY_TEST_SCENARIO", scenario);
    QTemporaryFile trace;
    QVERIFY(trace.open());
    trace.close();
    QVERIFY(qputenv("RELAY_TEST_READ_LOG", trace.fileName().toLocal8Bit()));
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    QStringList published;
    connect(&connection, &CodexConnection::changed, this, [&] {
        // Starting a refresh also publishes a state with no confirmed account.
        if (connection.connected() && !connection.account().isEmpty())
            published.append(connection.account());
    });
    connection.start(m_peer);
    QTRY_VERIFY_WITH_TIMEOUT(published.size() >= expected.size() || !connection.error().isEmpty(),
                             1500);
    const auto account = connection.account();
    const bool connected = connection.connected();
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
    QVERIFY(trace.open());
    const auto reads = trace.readAll();
    QCOMPARE(reads.count('\n'), expected.size());
    QCOMPARE(published, expected);
    QCOMPARE(account, expected.last());
    QVERIFY(connected);
}

void ConnectionTest::homeBeforeAccount()
{
    const auto home = m_bin.filePath("not created yet");
    QVERIFY(!QFileInfo::exists(home));
    QVERIFY(qputenv("RELAY_TEST_HOME", home.toLocal8Bit()));
    qputenv("RELAY_TEST_SCENARIO", "account-hang");
    CodexConnection connection(1000);
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    QString reported;
    connect(&connection, &CodexConnection::changed, this, [&] {
        if (connection.connecting() && connection.error().isEmpty())
            reported = connection.codexHome();
    });
    connection.start(m_peer);
    QTRY_VERIFY(!reported.isEmpty() || !connection.error().isEmpty());
    QCOMPARE(reported, home);
    QVERIFY(!QFileInfo::exists(home));
    QVERIFY(!connection.connected());
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
}

void ConnectionTest::recoverAfterBadLine_data()
{
    QTest::addColumn<QByteArray>("scenario");
    QTest::addColumn<QString>("reason");
    QTest::newRow("broken") << QByteArray("broken") << QString("JSON");
    QTest::newRow("oversized") << QByteArray("oversized") << QString("16 MiB");
    QTest::newRow("empty object") << QByteArray("empty-object") << QString("RPC");
    QTest::newRow("bad error before initialize") << QByteArray("bad-error") << QString("RPC");
    QTest::newRow("fractional id rounded to pending id") << QByteArray("rounded-id") << QString("RPC");
    QTest::newRow("fractional code rounded to integer") << QByteArray("rounded-code") << QString("RPC");
    QTest::newRow("scalar update") << QByteArray("scalar-update") << QString("RPC");
}

void ConnectionTest::recoverAfterBadLine()
{
    QFETCH(QByteArray, scenario);
    QFETCH(QString, reason);
    qputenv("RELAY_TEST_SCENARIO", scenario);
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.start(m_peer);
    QTRY_VERIFY(!connection.connecting());
    QVERIFY2(connection.connected(), qPrintable(connection.error()));
    QCOMPARE(connection.account(), "Signed out");
    QVERIFY(connection.protocolWarning().contains(reason));
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
}

void ConnectionTest::rejectionReasonsSurviveExit()
{
    qputenv("RELAY_TEST_SCENARIO", "damaged-exit");
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.start(m_peer);
    QTRY_VERIFY(!connection.connecting());
    QVERIFY(connection.error().contains("43"));
    QVERIFY(connection.protocolWarning().contains("JSON"));
    QVERIFY(connection.protocolWarning().contains("RPC"));
    QVERIFY(connection.protocolWarning().contains("incomplete"));
    QVERIFY(!connection.protocolWarning().contains("private"));
    qunsetenv("RELAY_TEST_SCENARIO");
    connection.retry();
    QTRY_VERIFY(connection.connected());
    QVERIFY(connection.protocolWarning().isEmpty());
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
}

void ConnectionTest::translatedWarnings()
{
    class Translator final : public QTranslator
    {
    public:
        bool isEmpty() const override { return false; }
        QString translate(const char *, const char *source, const char *, int) const override
        {
            if (qstrcmp(source, "Skipped invalid JSON from Codex.") == 0)
                return "invalid message";
            if (qstrcmp(source, "Skipped an invalid RPC message from Codex.") == 0)
                return "message";
            return {};
        }
    } translator;
    QVERIFY(QCoreApplication::installTranslator(&translator));
    qputenv("RELAY_TEST_SCENARIO", "overlapping-warnings");
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.start(m_peer);
    QTRY_VERIFY(connection.connected());
    QCOMPARE(connection.protocolWarning(), "invalid message\nmessage");
    QTRY_COMPARE(connection.diagnostics().entries.size(), 2);
    for (const auto &entry : connection.diagnostics().entries) {
        QVERIFY(entry.code == relay::Diagnostic::InvalidJson || entry.code == relay::Diagnostic::InvalidRpc);
        QCOMPARE(entry.count, 2);
    }
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
}

void ConnectionTest::largeNotification()
{
    qputenv("RELAY_TEST_SCENARIO", "large");
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    QTimer heartbeat;
    QElapsedTimer elapsed;
    qint64 longest = 0;
    const auto sample = [&] {
        longest = qMax(longest, elapsed.restart());
    };
    connect(&heartbeat, &QTimer::timeout, this, sample);
    elapsed.start();
    heartbeat.start(5);
    connection.start(m_peer);
    QTRY_VERIFY(connection.connected());
    sample();
    heartbeat.stop();
    QVERIFY(connection.protocolWarning().isEmpty());
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
    qInfo() << "Longest event loop gap (ms):" << longest;
    QVERIFY(longest < 200);
}

void ConnectionTest::startupFailure_data()
{
    QTest::addColumn<QByteArray>("scenario");
    QTest::addColumn<QString>("reason");
    QTest::newRow("wrong CLI") << QByteArray("wrong-tool") << QString("version");
    QTest::newRow("probe timeout") << QByteArray("slow-probe") << QString("timed out");
    QTest::newRow("exit") << QByteArray("exit") << QString("42");
    QTest::newRow("RPC error") << QByteArray("reject") << QString("rejected initialize");
    QTest::newRow("invalid home") << QByteArray("invalid-home") << QString("data directory");
    QTest::newRow("resource home") << QByteArray("resource-home") << QString("data directory");
    QTest::newRow("invalid account") << QByteArray("invalid-account") << QString("account status");
    QTest::newRow("initialize timeout") << QByteArray("hang") << QString("respond to initialize");
    QTest::newRow("account timeout")
        << QByteArray("account-hang") << QString("respond to account/read");
}

void ConnectionTest::startupFailure()
{
    QFETCH(QByteArray, scenario);
    QFETCH(QString, reason);
    qputenv("RELAY_TEST_SCENARIO", scenario);
    CodexConnection connection(500);
    connection.start(m_peer);
    QTRY_VERIFY(!connection.connecting());
    QVERIFY(!connection.connected());
    QVERIFY2(connection.error().contains(reason), qPrintable(connection.error()));
    QVERIFY(!connection.error().contains("private"));
    QVERIFY(connection.account().isEmpty());
}

void ConnectionTest::closeBeforeStartup()
{
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.shutdown();
    connection.start(m_peer);
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
    QCOMPARE(connection.generation(), 0);
    QVERIFY(!connection.connecting());
}

void ConnectionTest::closeDuringProbe()
{
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.start(m_peer);
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
    QVERIFY(!connection.connecting());
    QVERIFY(!connection.connected());
    QVERIFY(connection.error().isEmpty());
}

void ConnectionTest::closeUnresponsiveServer()
{
    qputenv("RELAY_TEST_SCENARIO", "ignore-eof");
    CodexConnection connection;
    QSignalSpy stopped(&connection, &CodexConnection::stopped);
    connection.start(m_peer);
    QTRY_VERIFY(connection.connected());
    connection.shutdown();
    QTRY_COMPARE(stopped.size(), 1);
    QVERIFY(connection.error().isEmpty());
}

void ConnectionTest::destroyActiveConnection()
{
    const auto lockPath = m_bin.filePath("active-peer.lock");
    QLockFile probe(lockPath);
    qputenv("RELAY_TEST_PEER_LOCK", lockPath.toLocal8Bit());
    qputenv("RELAY_TEST_SCENARIO", "ignore-eof");
    auto connection = std::make_unique<CodexConnection>();
    connection->start(m_peer);
    QTRY_VERIFY(connection->connected());
    QVERIFY(!probe.tryLock());
    QElapsedTimer timer;
    timer.start();
    connection.reset();
    const auto elapsed = timer.elapsed();
    qInfo() << "Active connection destruction (ms)" << elapsed;
    QVERIFY(QTest::qWaitFor([&] { return probe.tryLock(); }, 5000));
    QVERIFY(elapsed < 250);
}

QTEST_GUILESS_MAIN(ConnectionTest)
#include "tst_connection.moc"
