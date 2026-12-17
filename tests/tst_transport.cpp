#include "JsonLineProcess.h"

#include <QCoreApplication>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTemporaryDir>
#include <QTest>

using relay::JsonLineProcess;
using relay::JsonLineReader;
using LineError = JsonLineReader::Error;

class TransportTest : public QObject
{
    Q_OBJECT

private slots:
    void initTestCase();
    void everyByteBoundary();
    void oversizedLineIsRejectedOnce();
    void roundTrip();
    void stalledPeerBoundsPendingWrites();
    void wholeRecordsAndWriteRecovery();
    void burstPreservesOrder();
    void drainBeforeExitAndRestart();
    void forcedExit();
    void failedLaunch();

private:
    QString m_peer;
};

void TransportTest::initTestCase()
{
    m_peer = QStandardPaths::findExecutable("relay_test_peer",
                                            {QCoreApplication::applicationDirPath()});
    QVERIFY(!m_peer.isEmpty());
}

void TransportTest::everyByteBoundary()
{
    const auto data = QStringLiteral("{\"text\":\"中文\"}\r\n{\"id\":2}\n").toUtf8();
    const QList<QByteArray> expected = {QStringLiteral("{\"text\":\"中文\"}\r").toUtf8(), R"({"id":2})"};
    const QByteArrayView bytes(data);
    for (qsizetype split = 0; split <= bytes.size(); ++split) {
        JsonLineReader reader;
        QSignalSpy errors(&reader, &JsonLineReader::lineRejected);
        QList<QByteArray> messages;
        connect(&reader, &JsonLineReader::lineReceived, this,
                [&](const QByteArray &line) { messages.append(line); });

        reader.append(bytes.first(split));
        QCOMPARE(messages.size(), bytes.first(split).count('\n'));
        reader.append(bytes.sliced(split));
        reader.finish();
        QCOMPARE(errors.size(), 0);
        QCOMPARE(messages, expected);
    }
}

void TransportTest::oversizedLineIsRejectedOnce()
{
    JsonLineReader reader;
    QSignalSpy errors(&reader, &JsonLineReader::lineRejected);
    QSignalSpy messages(&reader, &JsonLineReader::lineReceived);

    const QByteArray padding(JsonLineReader::MaxLineBytes - 2, ' ');
    reader.append(padding);
    reader.append("{}\n");
    QCOMPARE(messages.size(), 1);
    QCOMPARE(errors.size(), 0);

    reader.append(padding);
    reader.append("   ");
    QCOMPARE(errors.size(), 1);
    QCOMPARE(errors.first().first().value<LineError>(), LineError::LineTooLong);
    reader.append("{\"id\":2}\n{\"id\":3}\n");
    reader.finish();
    QCOMPARE(errors.size(), 1);
    QCOMPARE(messages.size(), 2);
    QCOMPARE(messages.last().first().toByteArray(), R"({"id":3})");
}

void TransportTest::roundTrip()
{
    JsonLineProcess child;
    QSignalSpy started(&child, &JsonLineProcess::started);
    QSignalSpy finished(&child, &JsonLineProcess::finished);
    QSignalSpy errors(&child, &JsonLineProcess::processError);
    QSignalSpy rejected(&child, &JsonLineProcess::lineRejected);
    QList<QJsonObject> messages;
    connect(&child, &JsonLineProcess::lineReceived, this,
            [&](const QByteArray &line) { messages.append(QJsonDocument::fromJson(line).object()); });
    qint64 stderrBytes = 0;
    connect(&child, &JsonLineProcess::standardErrorRead, this,
            [&](qint64 count) { stderrBytes += count; });

    const QJsonObject request{{"id", 3}, {"text", QStringLiteral("第一行\n第二行")}};
    const auto bytes = QJsonDocument(request).toJson(QJsonDocument::Compact);
    QVERIFY(!child.send(bytes));
    QVERIFY(child.start(m_peer, {"exchange"}));
    QVERIFY(!child.start(m_peer, {"wait"}));
    QTRY_COMPARE(messages.size(), 1);
    QTRY_COMPARE(stderrBytes, 8);
    QCOMPARE(started.size(), 1);
    QCOMPARE(messages.first().value("id").toInt(), 1);
    QVERIFY(child.send(bytes));
    QTRY_COMPARE(messages.size(), 3);
    QCOMPARE(messages.last(), request);
    const QJsonObject followUp{{"id", 4}};
    QVERIFY(child.send(QJsonDocument(followUp).toJson(QJsonDocument::Compact)));
    child.closeInput();
    QVERIFY(!child.send(bytes));
    QTRY_COMPARE(finished.size(), 1);

    QCOMPARE(finished.first().at(0).toInt(), 0);
    QCOMPARE(finished.first().at(1).value<QProcess::ExitStatus>(), QProcess::NormalExit);
    const QList<QJsonObject> expected = {
        {{"id", 1}}, {{"text", QStringLiteral("中文")}}, request, followUp};
    QCOMPARE(messages, expected);
    QCOMPARE(stderrBytes, 8);
    QCOMPARE(errors.size(), 0);
    QCOMPARE(rejected.size(), 0);
}

void TransportTest::stalledPeerBoundsPendingWrites()
{
    JsonLineProcess child;
    QSignalSpy ready(&child, &JsonLineProcess::lineReceived);
    QSignalSpy finished(&child, &JsonLineProcess::finished);
    QVERIFY(child.start(m_peer, {"stalled"}));
    QTRY_COMPARE(ready.size(), 1);
    const QByteArray chunk(65536, 'x');
    int accepted = 0;
    while (accepted < 64 && child.send(chunk))
        ++accepted;
    const bool stillFull = !child.send(chunk);
    const auto *process = child.findChild<QProcess *>();
    const qint64 queued = process ? process->bytesToWrite() : -1;
    child.kill();
    QTRY_COMPARE(finished.size(), 1);
    QVERIFY(accepted > 0);
    QVERIFY(accepted < 64);
    QVERIFY(stillFull);
    QVERIFY(queued > 0);
    QVERIFY(queued <= JsonLineProcess::MaxPendingWriteBytes);
}

void TransportTest::wholeRecordsAndWriteRecovery()
{
    JsonLineProcess child;
    QSignalSpy started(&child, &JsonLineProcess::started);
    QSignalSpy lines(&child, &JsonLineProcess::lineReceived);
    QSignalSpy finished(&child, &JsonLineProcess::finished);
    QVERIFY(child.start(m_peer, {"drain"}));
    QTRY_COMPARE(started.size(), 1);
    constexpr auto limit = JsonLineProcess::MaxPendingWriteBytes;
    QVERIFY(!child.send("two\nlines"));
    const bool tooLong = child.send(QByteArray(limit, 'x'));
    QVERIFY(child.send(QByteArray(limit - 1, 'x')));
    QTRY_VERIFY(!lines.isEmpty());
    QVERIFY(child.send(QByteArray(limit - 1, 'x')));
    child.closeInput();
    QTRY_COMPARE(finished.size(), 1);
    QVERIFY(!tooLong);
    QCOMPARE(lines.size(), 2);
    for (const auto &args : lines)
        QCOMPARE(QJsonDocument::fromJson(args.first().toByteArray()).object().value("length").toInt(), limit - 1);
}

void TransportTest::burstPreservesOrder()
{
    JsonLineProcess child;
    QSignalSpy finished(&child, &JsonLineProcess::finished);
    QSignalSpy rejected(&child, &JsonLineProcess::lineRejected);
    QList<int> ids;
    qint64 stderrBytes = 0;
    connect(&child, &JsonLineProcess::lineReceived, this,
            [&](const QByteArray &line) { ids.append(QJsonDocument::fromJson(line).object().value("id").toInt(-1)); });
    connect(&child, &JsonLineProcess::standardErrorRead, this,
            [&](qint64 count) { stderrBytes += count; });

    QVERIFY(child.start(m_peer, {"burst"}));
    QTRY_COMPARE(finished.size(), 1);
    QCOMPARE(finished.first().at(0).toInt(), 0);
    QCOMPARE(rejected.size(), 0);
    QCOMPARE(stderrBytes, 128 * 1024);
    QCOMPARE(ids.size(), 8192);
    for (int i = 0; i < ids.size(); ++i)
        QCOMPARE(ids.at(i), i);
}

void TransportTest::drainBeforeExitAndRestart()
{
    JsonLineProcess child;
    QStringList events;
    connect(&child, &JsonLineProcess::lineReceived, this, [&](const QByteArray &line) {
        events.append(QString::number(QJsonDocument::fromJson(line).object().value("id").toInt()));
    });
    connect(&child, &JsonLineProcess::lineRejected, this, [&](LineError reason) {
        QCOMPARE(reason, LineError::TruncatedLine);
        events.append("truncated");
    });
    connect(&child, &JsonLineProcess::finished, this, [&](int code, QProcess::ExitStatus status) {
        QCOMPARE(status, QProcess::NormalExit);
        QCOMPARE(code, 23);
        events.append("finished");
    });

    for (int i = 0; i < 2; ++i) {
        events.clear();
        QVERIFY(child.start(m_peer, {"incomplete"}));
        QTRY_VERIFY(events.contains("finished"));
        QCOMPARE(events, QStringList({"1", "2", "truncated", "finished"}));
        QVERIFY(!child.send({}));
    }
}

void TransportTest::forcedExit()
{
    JsonLineProcess child;
    QSignalSpy messages(&child, &JsonLineProcess::lineReceived);
    QSignalSpy errors(&child, &JsonLineProcess::processError);
    QSignalSpy finished(&child, &JsonLineProcess::finished);
    QVERIFY(child.start(m_peer, {"wait"}));
    QTRY_COMPARE(messages.size(), 1);
    child.kill();
    QTRY_COMPARE(finished.size(), 1);
    QCOMPARE(finished.first().at(1).value<QProcess::ExitStatus>(), QProcess::CrashExit);
    QCOMPARE(errors.size(), 0);
}

void TransportTest::failedLaunch()
{
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    JsonLineProcess child;
    QSignalSpy errors(&child, &JsonLineProcess::processError);
    QSignalSpy finished(&child, &JsonLineProcess::finished);
    QVERIFY(child.start(directory.filePath("missing")));
    QTRY_COMPARE(errors.size(), 1);
    QCOMPARE(errors.first().first().value<QProcess::ProcessError>(), QProcess::FailedToStart);
    QCOMPARE(finished.size(), 0);
    QVERIFY(child.start(m_peer, {"wait"}));
    child.closeInput();
    QTRY_COMPARE(finished.size(), 1);
    QCOMPARE(finished.first().at(0).toInt(), 0);
}

QTEST_GUILESS_MAIN(TransportTest)

#include "tst_transport.moc"
