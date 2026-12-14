#include "core/command.h"
#include "agents/stdioagent.h"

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

    QString command(const Workers &group) const {
        return '"' + fixture + "\" " + group.name;
    }

private slots:
    void initTestCase() {
        QVERIFY(directory.isValid());
        QVERIFY(QFileInfo(fixture).isExecutable());
    }

    void stopAndReuse() {
        Workers stopped, parallel, restarted;
        Command a(directory.path()), b(directory.path());
        a.run(command(stopped));
        b.run(command(parallel));
        QTRY_VERIFY(stopped.connected() && parallel.connected());
        a.stop();
        QTRY_VERIFY(!a.busy() && stopped.closed());
        QCOMPARE(a.state(), "stopped");
        QVERIFY(b.busy() && parallel.connected());
        a.run(command(restarted));
        QTRY_VERIFY(restarted.connected());
        b.stop();
        QTRY_VERIFY(!b.busy() && parallel.closed());
        QVERIFY(a.busy() && restarted.connected());

        // A wrapper that exits first still leaves two workers to collect.
        QCOMPARE(restarted.launcher->write("exit"), 4);
        QTRY_VERIFY(!a.busy() && restarted.closed());
        QCOMPARE(a.state(), "exited");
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
        Command job(directory.path());
        job.run("./missing-command.exe");
        QTRY_COMPARE(job.state(), "failed");
        job.run(command(group));
        job.stop();
        QTRY_COMPARE(job.state(), "stopped");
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
        Workers commandGroup, agentGroup;
        {
            Command job(directory.path());
            ProbeAgent agent(fixture, agentGroup.name, false);
            job.run(command(commandGroup));
            agent.start({directory.path(), {}, "wait"});
            QTRY_VERIFY(commandGroup.connected() && agentGroup.connected());
        }
        QTRY_VERIFY(commandGroup.closed() && agentGroup.closed());
    }
};

QTEST_GUILESS_MAIN(TaskProcessTests)
#include "taskprocess_tests.moc"
