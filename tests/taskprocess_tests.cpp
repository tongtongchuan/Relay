#include "agents/stdioagent.h"
#include "transport/taskprocess.h"

#include <QFileInfo>
#include <QLocalServer>
#include <QLocalSocket>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <QUuid>

namespace {
class Workers {
public:
    const QString name = "relay-" + QUuid::createUuid().toString(QUuid::WithoutBraces);
    QLocalServer server;
    QLocalSocket *launcher = nullptr;
    QList<QLocalSocket *> connections;

    Workers() { server.listen(name); }

    bool connected() {
        while (server.hasPendingConnections())
            connections.append(server.nextPendingConnection());
        if (connections.size() != 3)
            return false;
        for (auto *socket : std::as_const(connections)) {
            if (socket->state() != QLocalSocket::ConnectedState || !socket->bytesAvailable())
                return false;
            if (socket->peek(1) == "0")
                launcher = socket;
        }
        return launcher != nullptr;
    }

    bool closed() const {
        for (const auto *socket : connections)
            if (socket->state() != QLocalSocket::UnconnectedState)
                return false;
        return connections.size() == 3;
    }
};

class ProbeAgent final : public StdioAgent {
public:
    ProbeAgent(const QString &program, const QString &server, bool graceful)
        : StdioAgent("ACP", program, nullptr), server(server), graceful(graceful) {}
    void start(const Turn &turn) override {
        launch(turn, {server, "0", graceful ? "graceful" : "hold"});
    }

private:
    void connected() override {
        if (graceful)
            ready();
    }
    void cancel() override { send({{"cancel", true}}); }
    void reply(const QJsonValue &, const Object &) override {}
    void receive(const Object &message) override {
        if (message["cancelled"].toBool())
            finish({}, true);
    }
    QString server;
    bool graceful;
};
}

class TaskProcessTests final : public QObject {
    Q_OBJECT
    const QString fixture = qEnvironmentVariable("RELAY_PROCESS_FIXTURE");
    QTemporaryDir directory;

private slots:
    void initTestCase() {
        QVERIFY(directory.isValid());
        QVERIFY(QFileInfo(fixture).isExecutable());
    }

    void stopAndReuse() {
        Workers stopped, parallel, restarted;
        TaskProcess a, b;
        a.start(fixture, {stopped.name});
        b.start(fixture, {parallel.name});
        QTRY_VERIFY(stopped.connected() && parallel.connected());
        a.killTree();
        QTRY_VERIFY(a.state() == QProcess::NotRunning && stopped.closed());
        QVERIFY(b.state() == QProcess::Running && parallel.connected());
        a.start(fixture, {restarted.name});
        QTRY_VERIFY(restarted.connected());
        b.killTree();
        QTRY_VERIFY(b.state() == QProcess::NotRunning && parallel.closed());
        QVERIFY(a.state() == QProcess::Running && restarted.connected());

        // A wrapper that exits first still leaves two workers to collect.
        QCOMPARE(restarted.launcher->write("exit"), 4);
        QTRY_VERIFY(a.state() == QProcess::NotRunning && restarted.closed());
        QCOMPARE(a.exitStatus(), QProcess::NormalExit);
        QCOMPARE(a.exitCode(), 0);
    }

    void shutdownDuringStartup() {
        Workers group;
        ProbeAgent agent(fixture, group.name, false);
        QSignalSpy done(&agent, &Agent::finished);
        agent.start({directory.path(), {}, "wait"});
        QTRY_VERIFY(group.connected());
        agent.interrupt();
        QTRY_VERIFY(done.size() == 1 && group.closed());
        QVERIFY(done.first().at(1).toBool());
    }

    void failedLaunchAndImmediateStop() {
        Workers group;
        TaskProcess job;
        QSignalSpy errors(&job, &QProcess::errorOccurred);
        job.start(directory.filePath("missing.exe"), {});
        QTRY_COMPARE(errors.size(), 1);
        QCOMPARE(job.error(), QProcess::FailedToStart);

        QSignalSpy done(&job, &QProcess::finished);
        connect(&job, &QProcess::started, &job, &TaskProcess::killTree);
        job.start(fixture, {group.name});
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(job.state(), QProcess::NotRunning);
    }

    void gracefulInterrupt() {
        Workers group;
        ProbeAgent agent(fixture, group.name, true);
        QSignalSpy done(&agent, &Agent::finished);
        agent.start({directory.path(), {}, "wait"});
        QTRY_VERIFY(group.connected());
        agent.interrupt();
        QTRY_VERIFY(done.size() == 1 && group.closed());
        QVERIFY(done.first().at(1).toBool());
        QVERIFY(QFileInfo::exists(directory.filePath("closed")));
    }

    void destroyWhileRunning() {
        Workers processGroup, agentGroup;
        {
            TaskProcess job;
            ProbeAgent agent(fixture, agentGroup.name, false);
            job.start(fixture, {processGroup.name});
            agent.start({directory.path(), {}, "wait"});
            QTRY_VERIFY(processGroup.connected() && agentGroup.connected());
        }
        QTRY_VERIFY(processGroup.closed() && agentGroup.closed());
    }
};

QTEST_GUILESS_MAIN(TaskProcessTests)
#include "taskprocess_tests.moc"
