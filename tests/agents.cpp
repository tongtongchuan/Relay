#include "core/agentregistry.h"
#include "agents/editpatches.h"
#include "rendering/diff/review.h"
#include "rendering/preview.h"
#include "transport/stdiotransport.h"

#include <QDir>
#include <QScopeGuard>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <QTranslator>
#include <QUrl>
#include <memory>

// Mark every lookup, so tests can distinguish local strings from identical CLI text.
class MarkerTranslator final : public QTranslator {
public:
    bool isEmpty() const override { return false; }
    QString translate(const char *, const char *source, const char *, int) const override {
        return "translated/" + QString::fromUtf8(source);
    }
};

class AgentTests : public QObject {
    Q_OBJECT
    QTemporaryDir home;
    QString root;
    QString fixture = qEnvironmentVariable("RELAY_AGENT_FIXTURE");
    QString args = R"(--acp "two words" "$HOME" ";")";

    std::unique_ptr<Agent> make(const QString &name, const char *mode) const {
        qputenv("RELAY_ADAPTER_CASE", mode);
        return std::unique_ptr<Agent>(AgentRegistry::create(name, fixture, name == "ACP" ? args : QString()));
    }

private slots:
    void initTestCase() {
        QCoreApplication::setApplicationVersion("9.8.7-test");
        QVERIFY(home.isValid());
        QVERIFY(QFileInfo::exists(fixture));
        root = home.filePath("test project");
        QVERIFY(QDir().mkpath(root));
        // The workbench opens projects by canonical path, and agents report paths
        // under their resolved working directory. Match that here: the macOS
        // temporary directory sits behind the /var -> /private/var symlink.
        root = QFileInfo(root).canonicalFilePath();
        QVERIFY(!root.isEmpty());
        qputenv("HOME", QFile::encodeName(root));
        qputenv("USERPROFILE", QFile::encodeName(root));
    }

    void registry() {
        const auto pi = AgentRegistry::describe("Pi", fixture);
        QVERIFY(pi["available"].toBool());
        QVERIFY(pi["supportsReadOnly"].toBool());
        QVERIFY(pi["supportsEffort"].toBool());
        QCOMPARE(pi["executable"].toString(), fixture);
        const auto acp = AgentRegistry::describe("ACP", fixture, args);
        QVERIFY(acp["available"].toBool());
        QVERIFY(!acp["supportsReadOnly"].toBool());
        QVERIFY(!acp["supportsEffort"].toBool());
        QVERIFY(!AgentRegistry::describe("ACP", fixture, "\"oops")["available"].toBool());
        QVERIFY(!AgentRegistry::describe("Other", fixture)["available"].toBool());
        QVERIFY(!AgentRegistry::describe("Codex", "./relative")["available"].toBool());
        QVERIFY(!AgentRegistry::describe("Pi", fixture, "--flag")["available"].toBool());

        auto agent = make("Unknown", "unused");
        QSignalSpy finished(agent.get(), &Agent::finished);
        agent->start({root, {}, "test"});
        agent->start({root, {}, "second"});
        QCOMPARE(finished.size(), 1);
        QVERIFY(!finished.first()[0].toString().isEmpty());

        const auto missing = root + "/missing-cli";
        const auto expected = AgentRegistry::describe("Pi", missing)["error"].toString();
        QVERIFY(!expected.isEmpty());
        agent.reset(AgentRegistry::create("Pi", missing));
        QSignalSpy failed(agent.get(), &Agent::finished);
        agent->start({root, {}, "test"});
        agent->interrupt();
        agent->start({root, {}, "second"});
        QCOMPARE(failed.size(), 1);
        QCOMPARE(failed.first().first().toString(), expected);
    }

    void transportFraming() {
        qputenv("RELAY_ADAPTER_CASE", "transport");
        StdioTransport stream;
        QSignalSpy starts(&stream, &StdioTransport::started);
        QSignalSpy messages(&stream, &StdioTransport::received);
        QSignalSpy failures(&stream, &StdioTransport::failed);
        QSignalSpy closed(&stream, &StdioTransport::closed);
        connect(&stream, &StdioTransport::started, &stream, [&] {
            stream.send({{"question", "hello\n世界"}});
        });
        connect(&stream, &StdioTransport::received, &stream, [&](const QJsonObject &message) {
            if (message["end"].toBool())
                stream.close();
        });
        stream.start(fixture, {}, root);
        stream.start(fixture, {}, root);
        QTRY_COMPARE(closed.size(), 1);
        stream.close();
        stream.send({{"late", true}});
        QCOMPARE(closed.size(), 1);
        QCOMPARE(starts.size(), 1);
        QCOMPARE(failures.size(), 0);
        QCOMPARE(messages.size(), 2);
        QCOMPARE(messages.first().first().toJsonObject()["answer"].toString(), "答复");
        QVERIFY(messages.last().first().toJsonObject()["end"].toBool());
    }

    void transportFailure_data() {
        QTest::addColumn<QByteArray>("mode");
        QTest::addColumn<StdioTransport::Failure>("failure");
        QTest::newRow("failed launch") << QByteArray("missing") << StdioTransport::Failure::Launch;
        QTest::newRow("unexpected exit") << QByteArray("crash") << StdioTransport::Failure::UnexpectedExit;
        QTest::newRow("invalid frame") << QByteArray("bad-frame") << StdioTransport::Failure::InvalidFrame;
    }

    void transportFailure() {
        QFETCH(QByteArray, mode);
        QFETCH(StdioTransport::Failure, failure);
        qputenv("RELAY_ADAPTER_CASE", mode);
        StdioTransport stream;
        QSignalSpy messages(&stream, &StdioTransport::received);
        QSignalSpy failures(&stream, &StdioTransport::failed);
        QSignalSpy closed(&stream, &StdioTransport::closed);
        // A protocol adapter can synchronously request shutdown in its error handler.
        connect(&stream, &StdioTransport::failed, &stream, &StdioTransport::close);
        stream.start(mode == "missing" ? home.filePath("missing") : fixture, {}, root);
        QTRY_COMPARE(closed.size(), 1);
        stream.close();
        QCOMPARE(failures.size(), 1);
        QCOMPARE(failures.first().first().value<StdioTransport::Failure>(), failure);
        QCOMPARE(messages.size(), mode == "bad-frame" ? 1 : 0);
        QCOMPARE(closed.size(), 1);
    }

    void pi_data() {
        QTest::addColumn<QByteArray>("mode");
        QTest::newRow("new") << QByteArray("pi-new");
        QTest::newRow("legacy end event") << QByteArray("pi-legacy");
        QTest::newRow("restore with model and effort") << QByteArray("pi-resume");
        QTest::newRow("writable with extension") << QByteArray("pi-extension");
    }

    void nodeScript() {
        // Exercise interpreter discovery without relying on a Node installation.
        const auto previousPath = qgetenv("PATH");
        const auto restorePath = qScopeGuard([previousPath] { qputenv("PATH", previousPath); });
        const auto node = root + "/node" + QString(QSysInfo::kernelType() == "winnt" ? ".exe" : "");
        QVERIFY(QFile::copy(fixture, node));
        QFile script(root + "/entry point.js");
        QVERIFY(script.open(QIODevice::WriteOnly));
        script.close();
        qputenv("PATH", QFile::encodeName(root + QDir::listSeparator()) + previousPath);
        qputenv("RELAY_ADAPTER_CASE", "pi-script");
        const auto info = AgentRegistry::describe("Pi", script.fileName());
        QCOMPARE(QFileInfo(info["interpreter"].toString()), QFileInfo(node));
        std::unique_ptr<Agent> agent(AgentRegistry::create("Pi", script.fileName()));
        QSignalSpy done(agent.get(), &Agent::finished);
        agent->start({root, {}, "hello\n世界"});
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
    }

    void pi() {
        QFETCH(QByteArray, mode);
        auto agent = make("Pi", mode.constData());
        QSignalSpy done(agent.get(), &Agent::finished);
        QSignalSpy ready(agent.get(), &Agent::threadReady);
        QSignalSpy answers(agent.get(), &Agent::assistant);
        QSignalSpy tools(agent.get(), &Agent::activity);
        QSignalSpy approvals(agent.get(), &Agent::approval);
        const bool resume = mode == "pi-resume";
        agent->start({root, resume ? "pi-thread" : "", "hello\n世界", resume ? "custom/model" : "",
                      mode == "pi-extension", resume ? "high" : ""});
        if (mode == "pi-extension") {
            QTRY_COMPARE(approvals.size(), 1);
            QCOMPARE(approvals.first().first().toMap()["detail"].toString(), "Proceed?");
            agent->decide(true);
        }
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
        QVERIFY(!done.first().last().toBool());
        QCOMPARE(ready.size(), 1);
        QCOMPARE(ready.first().first().toString(), "pi-thread");
        QCOMPARE(answers.size(), 2);
        QCOMPARE(answers.first()[1].toString(), "答");
        QCOMPARE(answers.last()[1].toString(), "答复");
        QVERIFY(answers.last()[2].toBool());
        const int tool = mode == "pi-extension" ? 1 : 0;
        QVERIFY(tools.size() > tool + 1);
        QCOMPARE(tools.at(tool)[1].toString(), "read");
        QCOMPARE(tools.at(tool + 1)[2].toString(), "read README.md");
        QCOMPARE(tools.at(tool + 1)[3].toString(), "test output");
        QCOMPARE(tools.last().last().toString(), "completed");
    }

    void piHandled() {
        auto agent = make("Pi", "pi-handled");
        QSignalSpy done(agent.get(), &Agent::finished);
        QSignalSpy ready(agent.get(), &Agent::threadReady);
        agent->start({root, {}, "hello\n世界"});
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
        QCOMPARE(ready.size(), 0);
    }

    void piAliases() {
        // No actual file is required. Pi expands the home prefix before
        // resolving relative paths. ACP filenames are already literal paths.
        const auto project = QDir::home().filePath("relay-aliases");
        const auto url = QUrl::fromLocalFile(project + "/src/a b.cpp").toString(QUrl::FullyEncoded);
        const QStringList aliases{"@src/a b.cpp", "src/a b.cpp", "~/relay-aliases/src/a b.cpp",
                                  "@~/relay-aliases/src/a b.cpp", QStringLiteral("src/a\u202fb.cpp"), url};
        EditPatches edits;
        for (const auto &name : aliases)
            edits.patch(project, name, "--- " + name + "\n+++ " + name + "\n@@ -1 +1 @@\n-a\n+b\n");
        edits.patch(project, {}, "--- @src/a b.cpp\n+++ @src/a b.cpp\n@@ -1 +1 @@\n-b\n+c\n");
        edits.patch(project, "~/outside", "--- ~/outside\n+++ ~/outside\n@@ -1 +1 @@\n-a\n+b\n");
        const Review::Patch pi(edits.snapshot());
        QCOMPARE(pi.changes().size(), 1);
        QCOMPARE(pi.changes().first().toMap()["path"].toString(), "src/a b.cpp");
        QCOMPARE(pi.changes().first().toMap()["added"].toInt(), aliases.size() + 1);
        EditPatches literal;
        literal.replace(project, "@src/a.cpp", "original", "new");
        literal.replace(project, "~/outside", "original", "new");
        const Review::Patch acp(literal.snapshot());
        QVERIFY(!acp.inspect("@src/a.cpp").isEmpty());
        QVERIFY(!acp.inspect("~/outside").isEmpty());
    }

    void editDiff_data() {
        QTest::addColumn<QString>("adapter");
        QTest::newRow("Pi") << "Pi";
        QTest::newRow("ACP") << "ACP";
    }

    void editDiff() {
        QFETCH(QString, adapter);
        auto agent = make(adapter, (adapter.toLower().toUtf8() + "-edit").constData());
        QSignalSpy patches(agent.get(), &Agent::diff);
        QSignalSpy done(agent.get(), &Agent::finished);
        agent->start({root, {}, "hello\n世界", {}, true});
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
        QVERIFY(!patches.isEmpty());
        const auto diff = patches.last().first().toString();
        Review::Patch patch(diff);
        QCOMPARE(patch.changes().size(), 3);
        const auto text = patch.inspect("a/文 件.txt").value("text").toString();
        QVERIFY(text.contains("-old\n+new\n"));
        QVERIFY(text.contains("+last\n"));
        QVERIFY(patch.inspect("failed").isEmpty());
        QVERIFY(!patch.inspect("second").isEmpty());
        QVERIFY(patch.inspect("large.txt")["truncated"].toBool());
        QVERIFY(patch.inspect("large.txt")["lines"].toList().size() <= PreviewLimits::maxLines);
        if (adapter == "Pi") {
            QVERIFY(text.contains("@@ -13,1 +13,1 @@"));
            QVERIFY(!text.contains("display-only"));
        } else {
            QVERIFY(patch.inspect("second")["text"].toString().contains("--- /dev/null\n+++ b/second\n"));
            QVERIFY(text.contains("+last\n same\n-old2\n+new2\n"));
            QVERIFY(!text.contains("-same\n"));
            QVERIFY(!text.contains("+end\n"));
        }
    }

    void titleOnlyApproval() {
        auto agent = make("ACP", "acp-title");
        QSignalSpy approvals(agent.get(), &Agent::approval);
        QSignalSpy done(agent.get(), &Agent::finished);
        agent->start({root, {}, "hello\n世界", {}, true});
        QTRY_COMPARE(approvals.size(), 1);
        const auto card = approvals.first().first().toMap();
        QVERIFY(card["canAccept"].toBool());
        QCOMPARE(card["detail"].toString(), QString(300, u'x') + " 末尾");
        agent->decide(true);
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
    }

    void acp_data() {
        QTest::addColumn<QByteArray>("mode");
        QTest::newRow("new") << QByteArray("acp-new");
        QTest::newRow("load with model") << QByteArray("acp-load");
        QTest::newRow("resume") << QByteArray("acp-resume");
    }

    void acp() {
        QFETCH(QByteArray, mode);
        auto agent = make("ACP", mode.constData());
        QSignalSpy done(agent.get(), &Agent::finished);
        QSignalSpy answers(agent.get(), &Agent::assistant);
        QSignalSpy tools(agent.get(), &Agent::activity);
        QSignalSpy approvals(agent.get(), &Agent::approval);
        QSignalSpy ready(agent.get(), &Agent::threadReady);
        agent->start({root, mode == "acp-new" ? "" : "acp-thread", "hello\n世界", mode == "acp-load" ? "fixture-model" : "", true});
        QTRY_COMPARE(approvals.size(), 1);
        const auto first = approvals.first().first().toMap();
        QVERIFY(first["canAccept"].toBool());
        QVERIFY(first["detail"].toString().contains("fixture"));
        agent->decide(true);
        QTRY_COMPARE(approvals.size(), 2);
        QVERIFY(!approvals.last().first().toMap()["canAccept"].toBool());
        agent->decide(true);
        QCOMPARE(approvals.size(), 2);
        agent->decide(false);
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
        QVERIFY(!done.first().last().toBool());
        QCOMPARE(ready.size(), 1);
        QCOMPARE(ready.first().first().toString(), "acp-thread");
        QCOMPARE(answers.size(), 7);
        QCOMPARE(answers.at(2)[1].toString(), "答复");
        QCOMPARE(answers.at(4)[1].toString(), "separate");
        QVERIFY(answers.at(2)[0] != answers.at(4)[0]);
        QCOMPARE(answers.last()[1].toString(), "finished");
        QVERIFY(answers.last()[2].toBool());
        QVERIFY(answers.at(2)[0] != answers.last()[0]);
        QCOMPARE(tools.size(), 2);
        QCOMPARE(tools.last()[1].toString(), "terminal");
        QCOMPARE(tools.last()[2].toString(), "test");
        QCOMPARE(tools.last()[3].toString(), "done");
        QCOMPARE(tools.last()[4].toString(), "completed");
    }

    void codex() {
        const auto version = QCoreApplication::applicationVersion();
        const auto restoreVersion = qScopeGuard([version] { QCoreApplication::setApplicationVersion(version); });
        QCoreApplication::setApplicationVersion({});
        auto agent = make("Codex", "codex-stream");
        QSignalSpy done(agent.get(), &Agent::finished);
        QSignalSpy answers(agent.get(), &Agent::assistant);
        QSignalSpy tools(agent.get(), &Agent::activity);
        QSignalSpy approvals(agent.get(), &Agent::approval);
        agent->start({root, "c", "hello\n世界", {}, false, "medium"});
        QTRY_COMPARE(approvals.size(), 1);
        QCOMPARE(approvals.first().first().toMap()["scope"].toString(), "Allow for this turn");
        agent->decide(true);
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
        QCOMPARE(answers.size(), 0);
        QCOMPARE(tools.size(), 3);
        QCOMPARE(tools.at(1)[3].toString(), "output");
        QCOMPARE(tools.last()[3].toString(), "output");
        QCOMPARE(tools.last()[4].toString(), "completed");
    }

    void translateApprovals_data() {
        QTest::addColumn<QString>("name");
        QTest::newRow("Codex") << "Codex";
        QTest::newRow("Pi") << "Pi";
        QTest::newRow("ACP") << "ACP";
    }

    void translateApprovals() {
        QFETCH(QString, name);
        auto agent = make(name, (name.toLower().toUtf8() + "-translate").constData());
        QSignalSpy done(agent.get(), &Agent::finished);
        QSignalSpy progress(agent.get(), &Agent::assistant);
        QSignalSpy approvals(agent.get(), &Agent::approval);
        const auto current = [&] { return approvals.last().first().toMap(); };
        agent->retranslate();
        QCOMPARE(approvals.size(), 0);
        agent->start({root, name == "Codex" ? "c" : "", "hello\n世界", {}, name != "Codex",
                      name == "Codex" ? "medium" : ""});
        // The marker follows both requests. The second must already be in the queue.
        QTRY_VERIFY(!progress.isEmpty() && progress.last()[1].toString() == "queued");
        QCOMPARE(approvals.size(), 1);
        auto expected = current();
        QVERIFY(expected["canAccept"].toBool());
        expected["scope"] = "translated/" + expected["scope"].toString();
        if (name == "Codex") {
            QCOMPARE(expected["reason"].toString(), "Allow once");
            expected["title"] = "translated/Grant additional permissions for this turn?";
        } else if (name == "Pi") {
            QCOMPARE(expected["title"].toString(), "Confirm");
            QCOMPARE(expected["detail"].toString(), "Allow once");
            expected["reason"] = "translated/" + expected["reason"].toString();
        }
        MarkerTranslator translator;
        QVERIFY(QCoreApplication::installTranslator(&translator));
        agent->retranslate();
        QCOMPARE(approvals.size(), 2);
        QCOMPARE(current(), expected);
        agent->decide(true);
        QCOMPARE(approvals.size(), 3);
        const auto second = current();
        const QString title = name == "Pi" ? "Confirm Pi extension request"
            : name == "Codex" ? "Allow file changes?" : "Allow tool call?";
        QCOMPARE(second["title"].toString(), "translated/" + title);
        QCOMPARE(second["canAccept"].toBool(), name == "Pi");
        if (name == "Codex") {
            QCOMPARE(second["reason"].toString(), "Allow command?");
            QCOMPARE(second["detail"].toString(),
                     "translated/This request cannot be approved because the operation details are missing.\nfixture cwd");
        } else {
            QCOMPARE(second["detail"].toString(), name == "Pi" ? "Allow command?" : "  Confirm\n");
            QVERIFY(second["reason"].toString().startsWith("translated/"));
        }
        QVERIFY(QCoreApplication::removeTranslator(&translator));
        agent->retranslate();
        QCOMPARE(approvals.size(), 4);
        QCOMPARE(current()["title"].toString(), title);
        QCOMPARE(current()["scope"].toString(), name == "Pi" ? "Confirm" : "Allow once");
        if (name != "Codex")
            QCOMPARE(current()["detail"], second["detail"]);
        QCOMPARE(done.size(), 0);
        agent->decide(false);
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(done.first().first().toString(), "");
        agent->retranslate();
        QCOMPARE(approvals.size(), 5);
        QVERIFY(current().isEmpty());
    }

    void failures_data() {
        QTest::addColumn<QString>("name");
        QTest::addColumn<QByteArray>("mode");
        QTest::addColumn<QString>("thread");
        QTest::addColumn<QString>("expected");
        QTest::newRow("sandbox override") << "Codex" << QByteArray("codex-unsafe") << "c" << "sandbox";
        QTest::newRow("invalid Pi ID") << "Pi" << QByteArray("unused") << "../other" << "ID";
        QTest::newRow("mismatched Pi ID") << "Pi" << QByteArray("pi-mismatch") << "pi-thread" << "ID";
        QTest::newRow("no model") << "Pi" << QByteArray("pi-no-model") << "" << "model";
        QTest::newRow("Pi rejection") << "Pi" << QByteArray("pi-failed") << "" << "test rejection";
        QTest::newRow("Pi final failure") << "Pi" << QByteArray("pi-error") << "" << "retry later";
        QTest::newRow("read-only ACP") << "ACP" << QByteArray("unused") << "" << "file access";
        QTest::newRow("ACP login required") << "ACP" << QByteArray("acp-auth") << "" << "requires authentication";
        QTest::newRow("unsupported ACP model") << "ACP" << QByteArray("acp-model") << "" << "missing";
        QTest::newRow("unsupported ACP version") << "ACP" << QByteArray("acp-version") << "" << "protocol version";
        QTest::newRow("unsupported ACP history") << "ACP" << QByteArray("acp-unavailable") << "thread" << "resume";
        QTest::newRow("no stderr leak") << "Pi" << QByteArray("crash") << "" << "37";
        QTest::newRow("oversized frame") << "Pi" << QByteArray("oversized") << "" << "too large";
    }

    void failures() {
        QFETCH(QString, name);
        QFETCH(QByteArray, mode);
        QFETCH(QString, thread);
        QFETCH(QString, expected);
        auto agent = make(name, mode.constData());
        QSignalSpy done(agent.get(), &Agent::finished);
        agent->start({root, thread, "hello\n世界", mode == "acp-model" ? "missing" : "", mode.startsWith("acp-")});
        QTRY_COMPARE(done.size(), 1);
        const QString error = done.first().first().toString();
        QVERIFY2(error.contains(expected), qPrintable(error));
        QVERIFY(!error.contains("private stderr content"));
        QVERIFY(!done.first().last().toBool());
    }

    void interruption() {
        for (const QString name : {"Pi", "ACP", "Codex"}) {
            auto agent = make(name, name == "Pi" ? "pi-abort" : name == "ACP" ? "acp-cancel" : "idle");
            QSignalSpy done(agent.get(), &Agent::finished);
            QSignalSpy tools(agent.get(), &Agent::activity);
            QSignalSpy approvals(agent.get(), &Agent::approval);
            agent->start({root, {}, "hello\n世界", {}, name == "ACP"});
            if (name == "Pi")
                QTRY_COMPARE(tools.size(), 1);
            if (name == "ACP")
                QTRY_COMPARE(approvals.size(), 1);
            agent->interrupt();
            agent->interrupt();
            QTRY_COMPARE_WITH_TIMEOUT(done.size(), 1, 2500);
            QVERIFY(done.first().last().toBool());
            QVERIFY(done.first().first().toString().isEmpty());
            if (name != "Codex")
                QVERIFY(QFileInfo::exists(root + "/" + name));
            if (name == "ACP")
                QVERIFY(approvals.last().first().toMap().isEmpty());
        }
    }
};

QTEST_GUILESS_MAIN(AgentTests)
#include "agents.moc"
