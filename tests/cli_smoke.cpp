#include "core/agentregistry.h"

#include <QDir>
#include <QFile>
#include <QProcessEnvironment>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTest>
#include <memory>

// Optional integration test. The actual clients see only temporary profiles
// and a synthetic model that speaks SSE on a loopback socket.
namespace {
const QByteArray answer = "hello from Relay";
const QByteArray chat =
    "data: {\"id\":\"chat-1\",\"object\":\"chat.completion.chunk\",\"model\":\"relay-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hello \"}}]}\n\n"
    "data: {\"id\":\"chat-1\",\"object\":\"chat.completion.chunk\",\"model\":\"relay-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"from Relay\"}}]}\n\n"
    "data: {\"id\":\"chat-1\",\"object\":\"chat.completion.chunk\",\"model\":\"relay-test\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n"
    "data: [DONE]\n\n";

const QByteArray responses = R"(event: response.created
data: {"type":"response.created","response":{"id":"resp_1","status":"in_progress","output":[]}}

event: response.output_item.added
data: {"type":"response.output_item.added","output_index":0,"item":{"id":"msg_1","type":"message","role":"assistant","content":[],"status":"in_progress"}}

event: response.output_text.delta
data: {"type":"response.output_text.delta","item_id":"msg_1","output_index":0,"content_index":0,"delta":"hello "}

event: response.output_text.delta
data: {"type":"response.output_text.delta","item_id":"msg_1","output_index":0,"content_index":0,"delta":"from Relay"}

event: response.output_item.done
data: {"type":"response.output_item.done","output_index":0,"item":{"id":"msg_1","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"hello from Relay"}]}}

event: response.completed
data: {"type":"response.completed","response":{"id":"resp_1","status":"completed","usage":{"input_tokens":5,"output_tokens":3,"total_tokens":8}}}

)";

bool save(const QString &path, const QByteArray &text) {
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(text) == text.size();
}

class LocalModel : public QTcpServer {
public:
    QList<QByteArray> bodies;

    LocalModel() {
        connect(this, &QTcpServer::newConnection, this, [this] {
            while (auto *socket = nextPendingConnection()) {
                connect(socket, &QTcpSocket::disconnected, socket, &QObject::deleteLater);
                connect(socket, &QTcpSocket::readyRead, this, [this, socket, request = QByteArray()]() mutable {
                    request += socket->readAll();
                    const auto head = request.indexOf("\r\n\r\n");
                    if (head < 0)
                        return;
                    int length = 0;
                    for (const auto &line : request.first(head).split('\n')) {
                        if (line.toLower().startsWith("content-length:"))
                            length = line.mid(15).trimmed().toInt();
                    }
                    const auto body = request.sliced(head + 4);
                    if (body.size() < length)
                        return;
                    const bool codex = request.startsWith("POST /v1/responses ");
                    if (codex || request.startsWith("POST /v1/chat/completions ")) {
                        bodies.append(body);
                        const auto &data = codex ? responses : chat;
                        socket->write("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: "
                                      + QByteArray::number(data.size()) + "\r\n\r\n" + data);
                    } else {
                        socket->write("HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                    }
                    socket->disconnectFromHost();
                });
            }
        });
    }
};
}

class CliSmoke final : public QObject {
    Q_OBJECT
    QTemporaryDir home;
    LocalModel model;
private slots:
    void initTestCase();
    void roundTrip_data() {
        QTest::addColumn<QString>("name");
        QTest::addColumn<QString>("acpProgram");
        QTest::newRow("Codex") << QString("Codex") << QString();
        QTest::newRow("Pi") << QString("Pi") << QString();
        QTest::newRow("Kimi-ACP-auth") << QString("ACP") << QString("kimi");
        QTest::newRow("OpenCode-ACP") << QString("ACP") << QString("opencode");
    }
    void roundTrip() {
        QFETCH(QString, name);
        QFETCH(QString, acpProgram);
        const bool acp = name == "ACP";
        const auto program = acp ? QStandardPaths::findExecutable(acpProgram) : QString();
        if (acp && program.isEmpty())
            QSKIP(qPrintable(acpProgram + " is not installed."));
        const auto args = acp ? QString("acp") : QString();
        const auto cli = AgentRegistry::describe(name, program, args);
        if (!cli["available"].toBool())
            QSKIP(qPrintable(cli["error"].toString()));
        const auto folder = home.filePath("项目 " + name + acpProgram);
        QVERIFY(QDir().mkpath(folder));
        QString previous;
        for (const auto prompt : {"relay-first", "relay-second"}) {
            const auto before = model.bodies.size();
            std::unique_ptr<Agent> client(AgentRegistry::create(name, program, args));
            QSignalSpy started(client.get(), &Agent::threadReady);
            QSignalSpy messages(client.get(), &Agent::assistant);
            QSignalSpy done(client.get(), &Agent::finished);
            QSignalSpy approvals(client.get(), &Agent::approval);
            const QString selection = name == "Pi" ? "relay/relay-test" : acp ? "" : "relay-test";
            client->start(Turn{folder, previous, prompt, selection, acp});
            QTRY_COMPARE_WITH_TIMEOUT(done.size(), 1, 25000);
            const auto error = done.first().first().toString();
            // Kimi 2.8.1 requires an interactive account login even with a local endpoint.
            if (acpProgram == "kimi" && error.contains("requires authentication")) {
                QCOMPARE(started.size(), 0);
                QCOMPARE(model.bodies.size(), before);
                qInfo("Kimi ACP requested sign-in before session creation.");
                return;
            }
            QVERIFY2(error.isEmpty(), qPrintable(error));
            QVERIFY(!done.first().last().toBool());
            QCOMPARE(approvals.size(), 0);
            QCOMPARE(started.size(), 1);
            const auto thread = started.first().first().toString();
            QVERIFY(!thread.isEmpty());
            if (!previous.isEmpty())
                QCOMPARE(thread, previous);
            previous = thread;
            QCOMPARE(model.bodies.size(), before + 1);
            QVERIFY(model.bodies.last().contains(prompt));
            if (QByteArray(prompt) == "relay-second")
                QVERIFY(model.bodies.last().contains("relay-first"));
            QVERIFY(messages.size() >= 2);
            QString streamed;
            for (const auto &event : messages) {
                if (!event.last().toBool())
                    streamed += event[1].toString();
            }
            QCOMPARE(streamed.toUtf8(), answer);
            QCOMPARE(messages.last()[1].toByteArray(), answer);
            QVERIFY(messages.last().last().toBool());
        }
    }
};

void CliSmoke::initTestCase() {
    QVERIFY(home.isValid());
    QVERIFY(model.listen(QHostAddress::LocalHost, 0));
    const auto url = "http://127.0.0.1:" + QByteArray::number(model.serverPort()) + "/v1";
    const auto codex = home.filePath("codex");
    const auto pi = home.filePath("pi");
    const auto kimi = home.filePath(".kimi-code");
    QVERIFY(QDir().mkpath(codex));
    QVERIFY(QDir().mkpath(pi));
    QVERIFY(QDir().mkpath(kimi));
    const QByteArray config = "model = \"relay-test\"\nmodel_provider = \"local-relay\"\n"
        "cli_auth_credentials_store = \"file\"\ncheck_for_update_on_startup = false\n"
        "[model_providers.local-relay]\nname = \"Local relay fixture\"\nwire_api = \"responses\"\n"
        "request_max_retries = 0\nstream_max_retries = 0\nbase_url = \"" + url + "\"\n";
    QVERIFY(save(codex + "/config.toml", config));
    QVERIFY(save(pi + "/models.json", R"({"providers":{"relay":{"baseUrl":")" + url
                 + R"(","api":"openai-completions","apiKey":"local-fixture","models":[{"id":"relay-test"}]}}})"));
    const QByteArray kimiConfig = "default_model = \"relay-test\"\n"
        "[models.relay-test]\nprovider = \"local\"\nmodel = \"relay-test\"\nmax_context_size = 32000\n"
        "[providers.local]\ntype = \"openai_legacy\"\napi_key = \"local-fixture\"\nbase_url = \"" + url + "\"\n";
    QVERIFY(save(kimi + "/config.toml", kimiConfig));
    const QByteArray opencode = R"({"model":"relay/relay-test","small_model":"relay/relay-test",
        "enabled_providers":["relay"],"provider":{"relay":{"npm":"@ai-sdk/openai-compatible","name":"Relay",
        "options":{"apiKey":"local-fixture","baseURL":")" + url + R"("},
        "models":{"relay-test":{"name":"Relay fixture","limit":{"context":32000,"output":4096}}}}},
        "agent":{"title":{"disable":true},"summary":{"disable":true}}})";
    QVERIFY(save(home.filePath("opencode.json"), opencode));
    const QStringList keep{"PATH", "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "SYSTEMROOT", "WINDIR",
                           "COMSPEC", "PATHEXT", "TMP", "TMPDIR", "TEMP", "LANG", "LC_ALL"};
    for (const auto &key : QProcessEnvironment::systemEnvironment().keys()) {
        if (!keep.contains(key.toUpper()))
            qunsetenv(key.toLocal8Bit());
    }
    for (auto name : {"HOME", "USERPROFILE", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME",
                      "APPDATA", "LOCALAPPDATA"})
        qputenv(name, QFile::encodeName(home.path()));
    qputenv("CODEX_HOME", QFile::encodeName(codex));
    qputenv("PI_CODING_AGENT_DIR", QFile::encodeName(pi));
    qputenv("OPENCODE_CONFIG", QFile::encodeName(home.filePath("opencode.json")));
    qputenv("OPENCODE_DISABLE_MODELS_FETCH", "1");
    qputenv("OPENCODE_DISABLE_DEFAULT_PLUGINS", "1");
    qputenv("OPENCODE_DISABLE_AUTOUPDATE", "1");
    qputenv("PI_OFFLINE", "1");
    qputenv("PI_SKIP_VERSION_CHECK", "1");
    qputenv("CODEX_DISABLE_UPDATE_CHECK", "1");
    qputenv("HTTP_PROXY", "http://127.0.0.1:1");
    qputenv("HTTPS_PROXY", "http://127.0.0.1:1");
    qputenv("NO_PROXY", "127.0.0.1,localhost");
}

QTEST_GUILESS_MAIN(CliSmoke)
#include "cli_smoke.moc"
