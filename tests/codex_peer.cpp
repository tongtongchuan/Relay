#include "ChatFixtures.h"
#include "protocol/Peer.h"

#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLockFile>
#include <QThread>

#include <algorithm>
#include <iostream>
#include <iterator>
#include <string_view>

namespace {

using peer::receive;
using peer::sample;
using peer::send;

int waitForEof()
{
    std::string line;
    return std::getline(std::cin, line) ? 1 : 0;
}

enum class Account { SignedOut, ChatGPT, ApiKey };
enum class Order { PlanBefore, PlanAfter, Queued, EchoBefore, EchoAfter };

struct PlanScenario {
    std::string_view name;
    Order order;
    Account initial;
    Account refresh;
    bool omitRefreshAccount = false;

    Account afterChange() const
    {
        return refresh == Account::SignedOut ? Account::ChatGPT : Account::SignedOut;
    }
};

const PlanScenario *findPlanScenario(std::string_view name)
{
    using enum Account;
    using enum Order;
    static constexpr PlanScenario cases[] = {
        {"plan-before", PlanBefore, SignedOut, ChatGPT},
        {"plan-after", PlanAfter, SignedOut, ChatGPT},
        {"plan-queued", Queued, SignedOut, ChatGPT},
        {"plan-echo-chatgpt-before", EchoBefore, ChatGPT, ChatGPT},
        {"plan-echo-chatgpt-after", EchoAfter, ChatGPT, ChatGPT},
        {"plan-echo-apikey-before", EchoBefore, ApiKey, ApiKey},
        {"plan-echo-apikey-after", EchoAfter, ApiKey, ApiKey},
        {"plan-echo-login-before", EchoBefore, SignedOut, ChatGPT},
        {"plan-echo-login-after", EchoAfter, SignedOut, ChatGPT},
        {"plan-echo-null-before", EchoBefore, SignedOut, SignedOut},
        {"plan-echo-null-after", EchoAfter, SignedOut, SignedOut},
        {"plan-echo-null-omitted-before", EchoBefore, SignedOut, SignedOut, true},
        {"plan-echo-null-omitted-after", EchoAfter, SignedOut, SignedOut, true},
    };
    const auto found = std::ranges::find(cases, name, &PlanScenario::name);
    return found == std::end(cases) ? nullptr : found;
}

enum class SwitchEvent {
    Accept, Reject, CloseNew, CloseBoth, CloseOther, Overflow, ClosedOverflow, AtLimit,
    MissingProvider, ClosedMissingProvider, RelativeCwd, ResourceCwd,
    ChangeFolderBefore, ChangeFolderAfter, ChangeModelBefore, EchoFolder
};

struct SwitchStep {
    const char *threadId = nullptr;
    SwitchEvent event = SwitchEvent::Accept;
    const char *unsubscribe = nullptr;
};

struct SwitchScenario {
    std::string_view name;
    SwitchStep next;
    SwitchStep retry{};
};

const SwitchScenario *findSwitchScenario(std::string_view name)
{
    using enum SwitchEvent;
    static constexpr SwitchStep retry{"chat-3", CloseOther, "chat-1"};
    static constexpr SwitchStep accepted{"chat-2", Accept, "chat-1"};
    static constexpr SwitchStep overflow{"chat-2", Overflow, "chat-2"};
    static constexpr SwitchStep retryOverflow{"chat-3", Overflow, "chat-3"};
    static constexpr SwitchScenario cases[] = {
        {"turn-reused-thread", {"chat-1", Accept}, retry},
        {"turn-reused-echo", {"chat-1", EchoFolder}, retry},
        {"turn-reused-cwd-before", {"chat-1", ChangeFolderBefore}, retry},
        {"turn-reused-cwd-after", {"chat-1", ChangeFolderAfter}, retry},
        {"turn-reused-model", {"chat-1", ChangeModelBefore}, retry},
        {"turn-distinct-thread", {"chat-2", ChangeFolderBefore, "chat-1"}},
        {"thread-switch", {"chat-2", Reject}, retry},
        {"thread-switch-closed", {"chat-2", CloseNew}, retry},
        {"thread-switch-both-closed", {"chat-2", CloseBoth}, {"chat-3", CloseOther}},
        {"thread-switch-no-provider", {"chat-2", MissingProvider, "chat-2"}, retry},
        {"thread-switch-invalid-cwd", {"chat-2", RelativeCwd, "chat-2"}, retry},
        {"thread-switch-incomplete-current", {"chat-1", MissingProvider}, retry},
        {"thread-switch-incomplete-invalid", {" ", RelativeCwd}, retry},
        {"thread-switch-incomplete-closed", {"chat-2", ClosedMissingProvider}, retry},
        {"thread-switch-overflow", overflow, {"chat-3", AtLimit, "chat-1"}},
        {"thread-switch-overflow-current", {"chat-1", Overflow}, retry},
        {"thread-switch-overflow-invalid", {" ", Overflow}, retry},
        {"thread-switch-overflow-closed", {"chat-2", ClosedOverflow}, retry},
        {"thread-unsubscribe", accepted},
        {"thread-switch-then-overflow", accepted, retryOverflow},
        {"thread-switch-twice", accepted, {"chat-3", Accept, "chat-2"}},
        {"thread-overflow-twice", overflow, retryOverflow},
    };
    const auto found = std::ranges::find(cases, name, &SwitchScenario::name);
    return found == std::end(cases) ? nullptr : found;
}

bool knownSimpleScenario(std::string_view name)
{
    static constexpr std::string_view cases[] = {
        "", "slow-probe", "wrong-tool", "exit", "damaged-exit", "hang", "reject", "broken",
        "oversized", "empty-object", "bad-error", "rounded-id", "rounded-code",
        "overlapping-warnings", "large", "invalid-home", "resource-home",
        "account-hang", "no-auth", "invalid-account", "sign-out-during", "sign-out-after",
        "repeat-null", "scalar-update", "early-update", "repeated-update", "during-refresh",
        "alternating", "update", "repeated-after", "mode-change", "later-update",
        "alternating-after", "ignore-eof", "thread-open", "thread-reject", "thread-timeout",
        "thread-relative", "thread-resource", "thread-no-id", "thread-no-provider",
        "thread-close-early", "thread-approval", "thread-approval-write-failure", "thread-close",
        "thread-approval-stale-dismiss", "thread-approval-limit", "thread-close-invalid", "thread-exit",
        "turn-replay", "turn-future", "turn-chat", "turn-reject", "turn-timeout", "turn-hold", "turn-close", "turn-exit",
        "turn-sign-out", "turn-sign-out-queued", "turn-unknown", "turn-no-auth",
        "turn-api-key", "turn-bedrock", "turn-gcp", "turn-sign-out-stale-send", "turn-bad-snapshot",
        "turn-bad-confirmation-items",
        "turn-sign-out-last-read", "turn-sign-out-after-last-read", "turn-stream",
        "turn-swap-text", "turn-swap-rows", "turn-reorder", "turn-no-model",
        "turn-settings", "turn-settings-invalid", "turn-settings-cwd-alone", "turn-settings-invalid-cwd",
        "turn-settings-model", "turn-settings-provider", "turn-settings-cwd",
        "turn-account-api-key", "turn-account-chatgpt",
    };
    return std::ranges::find(cases, name) != std::end(cases);
}

QJsonObject modeUpdate(Account account)
{
    QJsonValue mode = QJsonValue::Null;
    if (account == Account::ChatGPT)
        mode = "chatgpt";
    else if (account == Account::ApiKey)
        mode = "apikey";
    return {{"method", "account/updated"}, {"params", QJsonObject{{"authMode", mode}}}};
}

void closeThread(const QString &id)
{
    send({{"method", "thread/closed"}, {"params", QJsonObject{{"threadId", id}}}});
}

void updateSettings(const QString &threadId, const QJsonObject &settings)
{
    send({{"method", "thread/settings/updated"},
          {"params", QJsonObject{{"threadId", threadId}, {"threadSettings", settings}}}});
}

bool markWorkerReady(const QByteArray &scenario)
{
    // Wait until the worker has processed all preceding messages while the
    // window still has the corresponding updates in its event queue.
    send({{"id", "barrier"}, {"method", "test/barrier"}});
    if (receive().value("id") != "barrier")
        return false;
    QFile marker(QDir(qEnvironmentVariable("RELAY_TEST_FOLDER")).filePath(scenario));
    return marker.open(QIODevice::WriteOnly);
}

bool expectUnsubscribe(const QString &threadId)
{
    const auto request = receive();
    if (request.value("method") != "thread/unsubscribe"
        || request.value("params").toObject().value("threadId") != threadId)
        return false;
    QJsonObject reply{{"status", "unsubscribed"}};
    if (qEnvironmentVariableIsSet("RELAY_TEST_UNSUBSCRIBE_RESULT"))
        reply = QJsonDocument::fromJson(qgetenv("RELAY_TEST_UNSUBSCRIBE_RESULT")).object();
    send({{"id", request.value("id")}, {"result", reply}});
    closeThread(threadId);
    return true;
}

int switchReply(const SwitchStep &step, const QJsonValue &id, QJsonObject result, bool final)
{
    using enum SwitchEvent;
    switch (step.event) {
    case ChangeFolderBefore:
        updateSettings("chat-1", {{"cwd", result.value("cwd")}});
        break;
    case ChangeModelBefore:
        updateSettings("chat-1", {{"modelProvider", result.value("modelProvider")},
                                  {"model", result.value("model")}});
        // A later folder-only echo must preserve the staged model change.
        [[fallthrough]];
    case EchoFolder:
        updateSettings("chat-1", {{"cwd", qEnvironmentVariable("RELAY_TEST_FOLDER")
                                            + QStringLiteral("/实际 1")}});
        break;
    case Reject:
        send({{"id", id}, {"error", QJsonObject{{"code", -1}, {"message", "private path"}}}});
        return 0;
    case CloseNew:
    case CloseBoth:
        closeThread(step.threadId);
        if (step.event == CloseBoth)
            closeThread("chat-1");
        break;
    case CloseOther:
        closeThread("unrelated");
        break;
    case ClosedMissingProvider:
        closeThread(step.threadId);
        [[fallthrough]];
    case MissingProvider:
        result.remove("modelProvider");
        break;
    case RelativeCwd:
        result["cwd"] = "relative";
        break;
    case ResourceCwd:
        result["cwd"] = ":/virtual";
        break;
    case ClosedOverflow:
        closeThread(step.threadId);
        [[fallthrough]];
    case Overflow:
    case AtLimit:
        for (int i = 0; i < 256; ++i)
            closeThread(QString("other-%1").arg(i));
        closeThread(step.event == AtLimit ? "other-0" : "other-256");
        break;
    case ChangeFolderAfter:
    case Accept:
        break;
    }

    send({{"id", id}, {"result", result}});
    if (step.event == ChangeFolderAfter)
        updateSettings("chat-1", {{"cwd", result.value("cwd")}});
    if (step.unsubscribe && !expectUnsubscribe(step.unsubscribe))
        return 12;
    if (!final)
        return 0;

    // Only acknowledge the switch after all expected unsubscriptions.
    send(modeUpdate(Account::ChatGPT));
    const auto read = receive();
    if (read.value("method") != "account/read")
        return 13;
    send({{"id", read.value("id")}, {"result", sample("account")}});
    return 0;
}

bool correctReplies(const QByteArray &scenario, QJsonObject delta, QJsonObject turn)
{
    const bool reorder = scenario == "turn-reorder";
    const auto large = relay::test::correctionText(scenario);
    const auto publish = [&](const QString &id, const QString &text) {
        delta["itemId"] = id;
        delta["delta"] = text;
        send({{"method", "item/agentMessage/delta"}, {"params", delta}});
    };
    if (!reorder)
        publish("a", "a");
    publish("b", large);

    // Wait for the window to receive the streamed rows before correcting them.
    const auto marker = QDir(qEnvironmentVariable("RELAY_TEST_FOLDER")).filePath(scenario);
    for (int n = 0; n < 600 && !QFile::exists(marker); ++n)
        QThread::msleep(5);
    if (!QFile::exists(marker))
        return false;
    const QJsonObject first{{"type", "agentMessage"}, {"id", "a"}, {"text", reorder ? "a" : large}};
    const QJsonObject second{{"type", "agentMessage"}, {"id", "b"}, {"text", reorder ? large : "b"}};
    turn["status"] = "completed";
    turn["items"] = QJsonArray{first, second};
    turn["itemsView"] = "full";
    send({{"method", "turn/completed"},
          {"params", QJsonObject{{"threadId", delta.value("threadId")}, {"turn", turn}}}});
    return true;
}

void changeDestinationDuringTurn(const QByteArray &scenario, const QString &threadId)
{
    const auto folder = qEnvironmentVariable("RELAY_TEST_FOLDER");
    if (scenario == "turn-settings") {
        updateSettings(threadId, {{"modelProvider", "new-provider"}, {"model", "new-model"},
                                  {"cwd", folder}});
        updateSettings("other", {{"modelProvider", "other-provider"}, {"model", "other-model"},
                                 {"cwd", folder + "/other"}});
    } else if (scenario == "turn-settings-cwd-alone") {
        updateSettings(threadId, {{"cwd", folder}});
    } else if (scenario == "turn-settings-invalid-cwd") {
        for (const auto &cwd : QJsonArray{":/virtual", "relative", QJsonValue::Null})
            updateSettings(threadId, {{"modelProvider", "new-provider"}, {"model", "new-model"},
                                      {"cwd", cwd}});
    } else if (scenario == "turn-settings-invalid") {
        updateSettings(threadId, {{"modelProvider", "new-provider"}, {"model", 42}});
        updateSettings(threadId, {{"modelProvider", " "}, {"model", "new-model"}});
    }
}

bool changeDestinationAfterTurn(const QByteArray &scenario, const QString &threadId)
{
    const auto folder = qEnvironmentVariable("RELAY_TEST_FOLDER");
    if (scenario == "turn-account-api-key" || scenario == "turn-account-chatgpt") {
        const bool apiKey = scenario == "turn-account-api-key";
        send(modeUpdate(apiKey ? Account::ApiKey : Account::ChatGPT));
        const auto read = receive();
        if (read.value("method") != "account/read")
            return false;
        const QJsonObject account = apiKey ? QJsonObject{{"type", "apiKey"}}
                                            : QJsonObject{{"type", "chatgpt"}, {"planType", "plus"},
                                                          {"email", "other@example.invalid"}};
        send({{"id", read.value("id")},
              {"result", QJsonObject{{"requiresOpenaiAuth", true}, {"account", account}}}});
    } else {
        QJsonObject settings{{"modelProvider", "test-provider"}, {"model", "test-model-1"}};
        if (scenario == "turn-settings-provider")
            settings["modelProvider"] = "new-provider";
        else if (scenario == "turn-settings-model")
            settings["model"] = "new-model";
        else if (scenario == "turn-settings-cwd")
            settings["cwd"] = folder;
        else
            return true;
        updateSettings(threadId, settings);
    }
    return markWorkerReady(scenario);
}

bool conversation(const QByteArray &scenario, const QString &threadId, int firstTurn = 1)
{
    for (int i = firstTurn; i <= 2; ++i) {
        const auto request = receive();
        const auto id = request.value("id");
        const auto params = request.value("params").toObject();
        const auto input = params.value("input").toArray();
        const auto sandbox = params.value("sandboxPolicy").toObject();
        if (request.value("method") != "turn/start" || !id.isDouble()
            || params.value("threadId") != threadId || params.value("approvalPolicy") != "never"
            || sandbox.value("type") != "readOnly" || sandbox.value("networkAccess") != false
            || input.size() != 1 || input.first().toObject().value("type") != "text")
            return false;
        const auto prompt = input.first().toObject().value("text").toString();
        if (prompt.trimmed().isEmpty())
            return false;
        if (i == 1 && scenario == "turn-reject") {
            send({{"id", id}, {"error", QJsonObject{{"code", -1}, {"message", "private error"}}}});
            continue;
        }
        if (scenario == "turn-timeout")
            return waitForEof() == 0;

        const auto turnId = QString("turn-%1").arg(i);
        QJsonObject vars{{"id", id}, {"thread", threadId}, {"turn", turnId},
                         {"cwd", qEnvironmentVariable("RELAY_TEST_FOLDER")},
                         {"prompt", prompt}, {"answer", QString("Reply %1\n").arg(i) + prompt},
                         {"chunk", "partial"}, {"items", QJsonArray{}}, {"view", "summary"}};
        vars["progress"] = sample("turn", vars);
        vars["agent"] = sample("agent", vars);
        const auto frame = [&](const QString &name) { return sample(name, vars).toObject(); };
        if (scenario == "turn-replay" || scenario == "turn-future" || scenario == "turn-chat") {
            const bool mixed = i == 1 && scenario != "turn-chat";
            if (!peer::replay(mixed ? "synthetic" : "recorded", vars, scenario == "turn-future"))
                return false;
            if (scenario == "turn-future")
                break;
            continue;
        }

        send(frame("started"));
        if (scenario.startsWith("turn-swap-") || scenario == "turn-reorder") {
            send(frame("ack"));
            return correctReplies(scenario, frame("delta").value("params").toObject(),
                                  vars.value("progress").toObject());
        }
        send(frame("delta"));
        if (i == 1 && scenario == "turn-bad-confirmation-items") {
            vars["items"] = QJsonArray{vars.value("agent")};
            send(frame("completed"));
            auto progress = vars.value("progress").toObject();
            progress["items"] = QJsonObject{};
            vars["progress"] = progress;
            send(frame("ack"));
            continue;
        }
        send(frame("ack"));
        if (scenario == "turn-stream") {
            vars["chunk"] = QStringLiteral("0123456789abcde\n").repeated(128);
            for (int n = 0; n < 12; ++n) {
                send(frame("delta"));
                QThread::msleep(30);
            }
            send(frame("completed"));
            return true;
        }
        if (scenario == "turn-exit")
            return false;
        if (scenario == "turn-close" || scenario == "turn-hold") {
            if (scenario == "turn-close")
                closeThread(threadId);
            return waitForEof() == 0;
        }

        if (i == 1)
            changeDestinationDuringTurn(scenario, threadId);
        send(frame("itemCompleted"));
        if (scenario == "turn-bad-snapshot")
            vars["items"] = QJsonObject{};
        send(frame("completed"));
        if (i == 1 && !changeDestinationAfterTurn(scenario, threadId))
            return false;
        if (findSwitchScenario(scenario))
            break;
    }
    return true;
}

int signOutDuringStart(const QByteArray &scenario, const QString &root, const QJsonObject &started)
{
    const auto signOut = modeUpdate(Account::SignedOut);
    const bool staleSend = scenario == "turn-sign-out-stale-send";
    const bool queued = scenario == "turn-sign-out-queued";
    if (staleSend)
        send(started);
    if (scenario == "turn-sign-out" || staleSend) {
        send(signOut);
    } else {
        send({{"method", "account/updated"}, {"params", QJsonObject{}}});
        const auto refresh = receive();
        if (refresh.value("method") != "account/read")
            return 16;
        send(queued ? signOut : modeUpdate(Account::ApiKey));
        send({{"id", refresh.value("id")}, {"result", sample("account")}});
    }

    const auto read = receive();
    if (read.value("method") != "account/read")
        return 16;
    if (staleSend) {
        QFile marker(QDir(root).filePath("refresh-pending"));
        if (!marker.open(QIODevice::WriteOnly))
            return 17;
        return waitForEof();
    }
    // Exercise sign-out on either side of the last allowed read in a burst.
    const bool before = scenario == "turn-sign-out-last-read";
    if (before || scenario == "turn-sign-out-after-last-read") {
        if (before)
            send(signOut);
        send({{"id", read.value("id")},
              {"result", QJsonObject{{"requiresOpenaiAuth", true},
                                     {"account", QJsonObject{{"type", "apiKey"}}}}}});
        if (!before)
            send(signOut);
    }
    send(started);
    return waitForEof();
}

int workspace(const QByteArray &scenario, const SwitchScenario *folderSwitch)
{
    const auto root = qEnvironmentVariable("RELAY_TEST_FOLDER");
    QJsonObject late;
    for (int n = 1;; ++n) {
        const auto request = receive();
        if (request.isEmpty() && std::cin.eof())
            return 0;
        const auto id = request.value("id");
        const auto params = request.value("params").toObject();
        SwitchStep step;
        const bool switching = folderSwitch && n > 1;
        if (switching) {
            step = n == 2 ? folderSwitch->next : folderSwitch->retry;
            if (n > 3 || !step.threadId)
                return 9;
        } else if (n == 1) {
            using enum SwitchEvent;
            if (scenario == "thread-relative")
                step = {"chat-1", RelativeCwd, "chat-1"};
            else if (scenario == "thread-resource")
                step = {"chat-1", ResourceCwd, "chat-1"};
            else if (scenario == "thread-no-provider")
                step = {"chat-1", MissingProvider, "chat-1"};
        }
        const auto folder = switching ? root + "/second" : root;
        if (request.value("method") != "thread/start" || !id.isDouble()
            || params.value("cwd") != folder || params.value("sandbox") != "read-only"
            || params.value("approvalPolicy") != "never")
            return 9;

        const auto threadId = step.threadId ? QString(step.threadId) : QString("chat-%1").arg(n);
        auto result = sample("thread", {{"thread", threadId},
                                        {"model", QString("test-model-%1").arg(n)},
                                        {"cwd", folder + QStringLiteral("/实际 %1").arg(n)}}).toObject();
        const auto thread = result.value("thread");
        if (scenario == "turn-no-model")
            result.remove("model");
        send({{"method", "thread/started"}, {"params", QJsonObject{{"thread", thread}}}});
        if (step.threadId) {
            const bool final = switching && (n == 3 || !folderSwitch->retry.threadId);
            if (const int code = switchReply(step, id, result, final))
                return code;
            if (step.event == SwitchEvent::ChangeFolderAfter && !markWorkerReady(scenario))
                return 15;
            if ((scenario == "turn-reused-thread" || scenario == "turn-reused-echo") && n == 2
                && !conversation(scenario, threadId, 2))
                return 15;
            continue;
        }
        if (scenario == "thread-close-early" && n == 1) {
            closeThread(threadId);
            // A later, unrelated close must neither mask this one nor affect the next start.
            closeThread("chat-2");
        }
        if (scenario == "thread-exit")
            return 10;
        if (scenario == "thread-reject" && n == 1) {
            send({{"id", id}, {"error", QJsonObject{{"code", -1}, {"message", "private path"}}}});
            continue;
        }
        if (scenario == "thread-timeout" && n == 1) {
            late = {{"id", id}, {"result", result}};
            continue;
        }
        if (!late.isEmpty()) {
            send(late);
            late = {};
        }
        if (n == 1 && scenario == "thread-no-id")
            result["thread"] = QJsonObject{{"id", " "}};
        if (scenario == "thread-approval" || scenario == "thread-approval-stale-dismiss") {
            // A server request may share the pending thread/start ID.
            send(sample("approval", {{"id", id}, {"thread", threadId}, {"turn", "turn-1"}}).toObject());
            if (receive() != sample("denial", {{"id", id}}).toObject())
                return 11;
        }
        if (scenario == "thread-approval-write-failure" || scenario == "thread-approval-stale-dismiss"
            || scenario == "thread-approval-limit") {
            QString failedId;
            if (scenario == "thread-approval-limit") {
                for (int requestId = 1; requestId <= 4096; ++requestId) {
                    send({{"method", "serverRequest/resolved"},
                          {"params", QJsonObject{{"threadId", threadId}, {"requestId", requestId}}}});
                }
                failedId = "over-limit";
            } else {
                // A denial must echo this ID, so even an empty queue cannot fit it.
                failedId = QString(1024 * 1024, 'x');
            }
            send({{"method", "item/commandExecution/requestApproval"},
                  {"id", failedId},
                  {"params", QJsonObject{{"command", "private command"}}}});
            const auto count = std::distance(std::istreambuf_iterator<char>{std::cin}, {});
            const auto bytes = QByteArray::number(qint64(count));
            QFile report(QDir(root).filePath(scenario + "-bytes"));
            if (!report.open(QIODevice::WriteOnly) || report.write(bytes) != bytes.size())
                return 14;
            return 0;
        }
        if (n == 1 && scenario.startsWith("turn-sign-out"))
            return signOutDuringStart(scenario, root, {{"id", id}, {"result", result}});
        send({{"id", id}, {"result", result}});
        if (scenario.startsWith("turn-")) {
            if (n == 1 && !conversation(scenario, threadId))
                return 15;
            if (n == 2 && !expectUnsubscribe("chat-1"))
                return 12;
        } else if (scenario == "thread-close") {
            closeThread(threadId);
        } else if (scenario == "thread-close-invalid") {
            send({{"method", "thread/closed"}, {"params", QJsonObject{{"threadId", 42}}}});
        }
    }
}

void sendPlanReply(const PlanScenario &scenario, int n, const QJsonValue &id, bool changed)
{
    using enum Order;
    const auto order = scenario.order;
    const bool planFirst = order == EchoBefore || order == EchoAfter;
    const bool queued = order == Queued;
    auto account = n == 0 ? scenario.initial : scenario.refresh;
    if (changed)
        account = scenario.afterChange();
    QJsonObject result{{"requiresOpenaiAuth", true}, {"account", QJsonValue::Null}};
    if (n == 1 && scenario.omitRefreshAccount)
        result.remove("account");
    else if (account == Account::ApiKey)
        result["account"] = QJsonObject{{"type", "apiKey"}};
    else if (account == Account::ChatGPT)
        result["account"] = QJsonObject{{"type", "chatgpt"}, {"planType", "plus"},
                                        {"email", "test@example.invalid"}};

    const QJsonObject plan{{"method", "account/updated"},
                           {"params", QJsonObject{{"planType", "plus"}}}};
    const auto auth = modeUpdate(scenario.refresh);
    const auto &followUp = planFirst ? auth : plan;
    if (n == 0 && queued) {
        send(auth);
        send(plan);
    }
    if (n == 1 && (order == PlanBefore || order == EchoBefore))
        send(followUp);
    send({{"id", id}, {"result", result}});
    if (n == 0 && !queued)
        send(planFirst ? plan : auth);
    if (n == 1) {
        if (order == PlanAfter || order == EchoAfter)
            send(followUp);
        if (queued)
            send(auth);
        send({{"method", "unsupported"}, {"id", "after-plan"}});
    }
}

} // namespace

int main(int argc, char *argv[])
{
    using namespace std::literals;
    const auto scenario = qgetenv("RELAY_TEST_SCENARIO");
    const auto *plan = findPlanScenario(scenario);
    const auto *folderSwitch = findSwitchScenario(scenario);
    if (!plan && !folderSwitch && !knownSimpleScenario(scenario)) {
        std::cerr << "Unknown test scenario: " << scenario.constData() << std::endl;
        return 8;
    }
    if (argc == 2 && argv[1] == "--version"sv) {
        if (scenario == "slow-probe")
            QThread::sleep(15);
        std::cout << (scenario == "wrong-tool" ? "other 1.2.3" : "codex-cli 0.177.4") << std::endl;
        return 0;
    }
    if (argc != 3 || argv[1] != "app-server"sv || argv[2] != "--stdio"sv)
        return 1;

    QLockFile lifetime(qEnvironmentVariable("RELAY_TEST_PEER_LOCK"));
    if (qEnvironmentVariableIsSet("RELAY_TEST_PEER_LOCK") && !lifetime.tryLock())
        return 7;

    const auto init = receive();
    const auto client = init.value("params").toObject().value("clientInfo").toObject();
    const auto id = init.value("id");
    if (init.value("method") != "initialize" || !id.isDouble() || client.value("name") != "relay"
        || client.value("version").toString().isEmpty())
        return 2;
    if (scenario == "exit")
        return 42;
    if (scenario == "damaged-exit") {
        std::cout << "private bad line\n{}\npartial";
        return 43;
    }
    if (scenario == "hang")
        return waitForEof();
    if (scenario == "reject") {
        send({{"id", id}, {"error", QJsonObject{{"code", -1}, {"message", "private details"}}}});
        return waitForEof();
    }

    send(sample("configWarning").toObject());
    if (scenario == "broken")
        std::cout << "broken\n";
    if (scenario == "oversized")
        std::cout << std::string(16 * 1024 * 1024 + 1, 'x') << '\n';
    if (scenario == "empty-object")
        send({});
    if (scenario == "bad-error")
        send({{"id", id}, {"error", QJsonObject{}}});
    // Write the original decimal spellings. QJsonDocument would round them
    // before they reached the client under test.
    if (scenario == "rounded-id")
        std::cout << R"({"id":1.0000000000000001,"error":{"code":-1,"message":"bad id"}})" << '\n';
    if (scenario == "rounded-code")
        std::cout << R"({"id":1,"error":{"code":-32000.000000000001,"message":"bad code"}})" << '\n';
    if (scenario == "overlapping-warnings")
        std::cout << "bad\nbad\n{}\n{}\n";
    if (scenario == "large") {
        // A leading escape forces Qt to decode the rest of this long string.
        std::cout << R"({"method":"large","params":{"text":"\n)";
        const std::string chunk(4096, 'a');
        for (int i = 0; i < 4095; ++i)
            std::cout << chunk;
        std::cout << R"("}})" << '\n';
    }
    auto home = qEnvironmentVariable("RELAY_TEST_HOME",
                                     QDir::temp().filePath(QStringLiteral("测试 data")));
    if (scenario == "invalid-home")
        home = "relative";
    if (scenario == "resource-home")
        home = ":/synthetic";
    send({{"id", id}, {"result", sample("initialize", {{"home", home}})}});
    const auto initialized = receive();
    if (initialized.value("method") != "initialized" || initialized.contains("id"))
        return 4;

    auto lastId = id;
    QFile trace(qEnvironmentVariable("RELAY_TEST_READ_LOG"));
    if (qEnvironmentVariableIsSet("RELAY_TEST_READ_LOG")
        && !trace.open(QIODevice::Append | QIODevice::Unbuffered))
        return 6;
    const bool signOut = scenario == "sign-out-during" || scenario == "sign-out-after";
    const auto signedOut = modeUpdate(Account::SignedOut);
    bool changeSent = false;
    for (int n = 0;; ++n) {
        auto read = receive();
        // A read triggered by the echo arrives before the refusal. Keep
        // returning the old account until the actual change is sent.
        if (plan && read.value("id") == "after-plan") {
            if (read.value("error").toObject().value("code") != -32601)
                return 3;
            QThread::msleep(60);
            send(modeUpdate(plan->afterChange()));
            changeSent = true;
            read = receive();
        }
        if (read.isEmpty() && std::cin.eof())
            break;
        const auto nextId = read.value("id");
        if (read.value("method") != "account/read" || !nextId.isDouble() || lastId == nextId
            || read.value("params").toObject().value("refreshToken") != false)
            return 5;
        if (trace.isOpen() && trace.write("read\n") != 5)
            return 6;
        lastId = nextId;
        if (scenario == "account-hang")
            return waitForEof();
        if (plan) {
            sendPlanReply(*plan, n, nextId, changeSent);
            continue;
        }

        QJsonObject result{{"requiresOpenaiAuth", scenario != "no-auth"},
                           {"account", QJsonValue::Null}};
        if (scenario == "invalid-account")
            result.remove("requiresOpenaiAuth");
        if ((n == 1 && scenario != "repeat-null") || scenario.startsWith("turn-"))
            result["account"] = sample("account").toObject().value("account");
        if (scenario == "turn-unknown" || scenario == "turn-no-auth") {
            result["requiresOpenaiAuth"] = scenario != "turn-no-auth";
            result["account"] = QJsonObject{{"type", "future-provider"}};
        } else if (scenario == "turn-api-key") {
            result["account"] = QJsonObject{{"type", "apiKey"}};
        } else if (scenario == "turn-bedrock") {
            result["account"] = QJsonObject{{"type", "amazonBedrock"}};
        } else if (scenario == "turn-gcp") {
            result["account"] = QJsonObject{{"type", "gcp"}};
        }
        if (n == 2 && !signOut)
            result["account"] = QJsonObject{{"type", "apiKey"}};
        if (scenario == "sign-out-during" && n == 1)
            send(signedOut);
        if (scenario == "scalar-update")
            send({{"method", "account/updated"}, {"params", true}});
        if ((n == 0 && scenario == "early-update") || scenario == "repeated-update")
            send({{"method", "account/updated"}});
        const auto update = modeUpdate(n % 2 == 0 ? Account::ChatGPT : Account::ApiKey);
        if ((scenario == "during-refresh" && n == 1) || scenario == "alternating") {
            send(update);
            send(update);
        }
        send({{"id", nextId}, {"result", result}});
        if (folderSwitch || scenario.startsWith("thread-") || scenario.startsWith("turn-"))
            return workspace(scenario, folderSwitch);
        if (signOut && n == 0)
            send({{"method", "account/updated"}, {"params", QJsonObject{}}});
        if ((scenario == "sign-out-after" && n == 1) || scenario == "repeat-null")
            send(signedOut);
        if ((n == 0 && scenario == "update") || scenario == "repeated-after")
            send({{"method", "account/updated"}});
        if (((scenario == "mode-change" || scenario == "later-update") && n < 2)
            || (scenario == "during-refresh" && n == 0) || scenario == "alternating-after")
            send(update);
        if (scenario == "later-update" && n == 2) {
            QThread::msleep(350);
            send({{"method", "account/updated"}});
        }
    }
    if (scenario == "ignore-eof")
        QThread::sleep(15);
    return 0;
}
