#include "TurnStream.h"
#include "TurnDecoder.h"

#include <QJsonArray>
#include <QSignalSpy>
#include <QTest>

using relay::AppServerRpc;
using relay::TurnStream;
using relay::TurnUpdate;
using relay::Issue;
using Kind = TurnUpdate::Kind;

namespace {

QJsonObject turn(const QString &id = "turn", const QString &status = "inProgress",
                 const QJsonArray &items = {})
{
    return {{"id", id}, {"status", status}, {"items", items}};
}

QJsonObject agent(const QString &id, const QString &text)
{
    return {{"type", "agentMessage"}, {"id", id}, {"text", text}};
}

QJsonObject interruptedCall()
{
    return {{"type", "collabAgentToolCall"}, {"id", "call"}, {"tool", "wait"},
            {"senderThreadId", "chat"}, {"receiverThreadIds", QJsonArray{"other"}},
            {"agentsStates", QJsonObject{}}, {"status", "interrupted"}};
}

void confirmationTiming()
{
    QTest::addColumn<bool>("early");
    QTest::newRow("before confirmation") << true;
    QTest::newRow("after confirmation") << false;
}

} // namespace

class TurnTest : public QObject
{
    Q_OBJECT

private:
    AppServerRpc m_rpc;
    TurnStream m_stream{m_rpc};
    QList<TurnUpdate> m_updates;
    QJsonValue m_request;
    quint64 m_token = 0;

    void begin()
    {
        m_stream.start({{1, 1}, 1, "chat", ++m_token}, "question", 2000);
    }

    void accept(const QJsonObject &body = turn())
    {
        m_rpc.receive({{"id", m_request}, {"result", QJsonObject{{"turn", body}}}});
    }

    void notify(const QString &method, QJsonObject params, const QString &thread = "chat")
    {
        params.insert("threadId", thread);
        m_rpc.receive({{"method", method}, {"params", params}});
    }

    void delta(const QString &text, const QString &id = "one", const QString &turnId = "turn",
               const QString &thread = "chat")
    {
        notify("item/agentMessage/delta", {{"turnId", turnId}, {"itemId", id}, {"delta", text}}, thread);
    }

    void end(const QString &status = "completed", const QJsonArray &items = {})
    {
        notify("turn/completed", {{"turn", turn("turn", status, items)}});
    }

private slots:
    void initTestCase()
    {
        connect(&m_rpc, &AppServerRpc::outbound, this, [this](const QJsonObject &message) {
            m_request = message.value("id");
        });
        connect(&m_stream, &TurnStream::updated, this, [this](const TurnUpdate &update) {
            QCOMPARE(update.turn.source.request, m_token);
            m_updates.append(update);
        });
    }

    void init()
    {
        m_updates.clear();
        begin();
    }

    void cleanup()
    {
        m_stream.reset();
        m_rpc.reset();
    }

    void streaming()
    {
        accept();
        QCOMPARE(m_updates.size(), 1);
        QCOMPARE(m_updates.first().kind, Kind::Accepted);
        notify("item/started", {{"turnId", "turn"}, {"item", agent("one", "")}});
        for (int i = 0; i < 100; ++i)
            delta(QStringLiteral("你"));
        delta("second", "two");
        QCOMPARE(m_updates.size(), 1);
        QTRY_COMPARE(m_updates.size(), 2);
        const auto partial = m_updates.last();
        QCOMPARE(partial.kind, Kind::Streaming);
        QCOMPARE(partial.messages.size(), 2);
        QCOMPARE(partial.messages.first().text, QStringLiteral("你").repeated(100));
        QCOMPARE(partial.messages.last().text, "second");
        notify("item/completed", {{"turnId", "turn"}, {"item", agent("one", "corrected")}});
        notify("item/started", {{"turnId", "turn"}, {"item", agent("one", "")}});
        delta("after final");
        delta(" answer", "two");
        end();
        QCOMPARE(m_updates.size(), 4);
        const auto final = m_updates.at(2).messages;
        QCOMPARE(final.size(), 2);
        QCOMPARE(final.first().id, "one");
        QCOMPARE(final.first().text, "corrected");
        QVERIFY(!final.first().append);
        QVERIFY(final.last().append);
        QCOMPARE(partial.messages.last().text + final.last().text, "second answer");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QVERIFY(m_updates.last().error == Issue::None);
        QVERIFY(!m_stream.active());
        delta("late");
        end();
        QCOMPARE(m_updates.size(), 4);
    }

    void leadingBomInAssistantText()
    {
        accept();
        m_rpc.receiveLine(R"({"method":"item/agentMessage/delta","params":{"threadId":"chat",)"
                          R"("turnId":"turn","itemId":"reply","delta":"\ufeffanswer"}})");
        end();
        QCOMPARE(m_updates.size(), 3);
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 1);
        QCOMPARE(messages.first().text, QStringLiteral("\ufeffanswer"));
    }

    void incrementalDelivery()
    {
        accept();
        const QString first(240 * 1024, 'x');
        delta(first);
        QTRY_COMPARE(m_updates.size(), 2);
        delta("tail");
        QTRY_COMPARE(m_updates.size(), 3);
        const auto &change = m_updates.last().messages.first();
        QVERIFY(change.append);
        QCOMPARE(change.text, "tail");
        end("completed", {agent("one", first + "tail")});
        QCOMPARE(m_updates.size(), 4);
        QCOMPARE(m_updates.last().kind, Kind::Finished);
    }

    void early_data()
    {
        QTest::addColumn<bool>("completeBeforeReply");
        QTest::newRow("part before") << false;
        QTest::newRow("all before") << true;
    }

    void early()
    {
        QFETCH(bool, completeBeforeReply);
        notify("turn/started", {{"turn", turn("wrong")}});
        delta("foreign", "one", "turn", "other");
        delta("old", "one", "wrong");
        notify("turn/completed", {{"turn", turn("wrong", "completed")}});
        notify("turn/started", {{"turn", turn()}});
        delta("first");
        if (completeBeforeReply)
            end();
        QVERIFY(m_updates.isEmpty());
        accept();
        if (!completeBeforeReply) {
            delta(" second");
            delta("foreign", "one", "turn", "other");
            notify("turn/completed", {{"turn", turn("turn", "completed")}}, "other");
            notify("turn/completed", {{"turn", turn("wrong", "completed")}});
            QVERIFY(m_stream.active());
            end();
        }
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.size(), 1);
        QCOMPARE(m_updates.at(1).messages.first().text, completeBeforeReply ? "first" : "first second");
        QVERIFY(!m_stream.active());
    }

    void finalSnapshot()
    {
        accept();
        delta("partial");
        const QJsonObject echo{{"type", "userMessage"}, {"id", "question"}};
        end("completed", {echo, agent("one", "final"), agent("two", "only in snapshot")});
        QCOMPARE(m_updates.size(), 3);
        const auto messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 2);
        QCOMPARE(messages.first().text, "final");
        QCOMPARE(messages.last().text, "only in snapshot");
    }

    void snapshotOrder()
    {
        accept();
        delta("B", "two");
        end("completed", {agent("one", "A"), agent("two", "B")});
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 2);
        QCOMPARE(messages.first().id, "one");
        QCOMPARE(messages.last().id, "two");
    }

    void orderWithoutTextChanges_data()
    {
        QTest::addColumn<QJsonValue>("view");
        QTest::addColumn<bool>("reorder");
        QTest::addColumn<bool>("warn");
        QTest::newRow("default view") << QJsonValue(QJsonValue::Undefined) << true << false;
        QTest::newRow("complete list") << QJsonValue("full") << true << false;
        QTest::newRow("display summary") << QJsonValue("summary") << false << false;
        QTest::newRow("number") << QJsonValue(42) << false << true;
    }

    void orderWithoutTextChanges()
    {
        QFETCH(QJsonValue, view);
        QFETCH(bool, reorder);
        QFETCH(bool, warn);
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        accept();
        delta("B", "two");
        delta("A", "one");
        QTRY_COMPARE(m_updates.size(), 2);
        auto snapshot = turn("turn", "completed", {agent("one", "A"), agent("two", "B")});
        snapshot["itemsView"] = view;
        notify("turn/completed", {{"turn", snapshot}});
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QCOMPARE(warnings.size(), int(warn));
        QCOMPARE(m_updates.size(), reorder ? 4 : 3);
        if (reorder) {
            const auto &change = m_updates.at(2);
            QCOMPARE(change.kind, Kind::Streaming);
            QVERIFY(change.messages.isEmpty());
            QCOMPARE(change.replyOrder, QStringList({"one", "two"}));
        }
    }

    void invalidViewWithCorrection()
    {
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        delta("B", "two");
        auto snapshot = turn("turn", "failed", {agent("one", "A"), agent("two", "corrected")});
        snapshot["itemsView"] = 42;
        notify("turn/completed", {{"turn", snapshot}});
        accept();
        QCOMPARE(warnings.size(), 1);
        QCOMPARE(m_updates.size(), 3);
        const auto &change = m_updates.at(1);
        QVERIFY(change.replyOrder.isEmpty());
        QCOMPARE(change.messages.size(), 2);
        QCOMPARE(change.messages.first().text, "corrected");
        QCOMPARE(change.messages.last().text, "A");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QVERIFY(m_updates.last().error == Issue::Failed);
    }

    void earlierSnapshotOrder()
    {
        delta("B", "two");
        end("completed", {agent("one", "A"), agent("two", "B")});
        accept(turn("turn", "completed", {agent("two", "corrected")}));
        const auto &change = m_updates.at(1);
        QCOMPARE(change.replyOrder, QStringList({"one", "two"}));
        QCOMPARE(change.messages.first().text, "A");
        QCOMPARE(change.messages.last().text, "corrected");
    }

    void progressOrder_data() { confirmationTiming(); }

    void progressOrder()
    {
        QFETCH(bool, early);
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        delta("B", "two");
        auto done = turn("turn", "completed");
        done["itemsView"] = "notLoaded";
        if (early)
            notify("turn/completed", {{"turn", done}});
        auto response = turn("turn", "inProgress", {agent("one", "A"), agent("two", "old B")});
        response["itemsView"] = "full";
        accept(response);
        if (!early)
            notify("turn/completed", {{"turn", done}});
        QVERIFY(warnings.isEmpty());
        QCOMPARE(m_updates.size(), 3);
        const auto &update = m_updates.at(1);
        QCOMPARE(update.replyOrder, QStringList({"one", "two"}));
        QCOMPARE(update.messages.size(), 2);
        QCOMPARE(update.messages.first().text, "A");
        QCOMPARE(update.messages.last().text, "B");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
    }

    void liveOrderOnly()
    {
        accept();
        delta("B", "two");
        delta("A");
        QTRY_COMPARE(m_updates.size(), 2);
        const auto snapshot = turn("turn", "inProgress", {agent("one", ""), agent("two", "")});
        notify("turn/started", {{"turn", snapshot}});
        QTRY_COMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.last().replyOrder, QStringList({"one", "two"}));
        QVERIFY(m_updates.last().messages.isEmpty());
        delta("!");
        end();
        QCOMPARE(m_updates.size(), 5);
        const auto &change = m_updates.at(3);
        QVERIFY(change.replyOrder.isEmpty());
        QCOMPARE(change.messages.size(), 1);
        QVERIFY(change.messages.first().append);
        QCOMPARE(change.messages.first().text, "!");
    }

    void completionBeforeSeed_data()
    {
        QTest::addColumn<QString>("text");
        QTest::newRow("final text") << QString("b");
        QTest::newRow("final empty") << QString("");
    }

    void completionBeforeSeed()
    {
        QFETCH(QString, text);
        delta(QString(524285, 'x'));
        notify("item/started", {{"turnId", "turn"}, {"item", agent("two", "")}});
        end("completed", {agent("one", "a"), agent("two", text)});
        accept(turn("turn", "inProgress", {agent("two", "seed")}));
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QVERIFY(m_updates.last().error == Issue::None);
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 2);
        QCOMPARE(messages.first().text, "a");
        QCOMPARE(messages.last().text, text);
        QVERIFY(!m_stream.active());
    }

    void combinedLimit()
    {
        delta("original");
        end("completed", {agent("one", "corrected")});
        accept(turn("turn", "inProgress", {agent("two", QString(512 * 1024, 'x'))}));
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.last().kind, Kind::Unconfirmed);
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 1);
        QCOMPARE(messages.first().text, "original");
    }

    void startWithPlaceholder_data()
    {
        QTest::addColumn<QString>("existing");
        QTest::addColumn<bool>("final");
        QTest::addColumn<bool>("completedEarly");
        QTest::addColumn<QString>("expected");
        QTest::newRow("empty start") << QString() << false << false << QString("hello");
        QTest::newRow("completion before reply") << QString() << false << true << QString("hello");
        QTest::newRow("keep streamed text") << QString("delta") << false << false << QString("delta");
        QTest::newRow("keep empty final") << QString() << true << false << QString();
    }

    void startWithPlaceholder()
    {
        QFETCH(QString, existing);
        QFETCH(bool, final);
        QFETCH(bool, completedEarly);
        QFETCH(QString, expected);
        notify("item/started", {{"turnId", "turn"}, {"item", agent("one", "")}});
        if (!existing.isEmpty())
            delta(existing);
        if (final)
            notify("item/completed", {{"turnId", "turn"}, {"item", agent("one", "")}});
        auto done = turn("turn", "completed");
        done["itemsView"] = "notLoaded";
        if (completedEarly)
            notify("turn/completed", {{"turn", done}});
        accept(turn("turn", "inProgress", {agent("one", "hello")}));
        if (!completedEarly)
            notify("turn/completed", {{"turn", done}});
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.size(), 1);
        QCOMPARE(m_updates.at(1).messages.first().text, expected);
        QCOMPARE(m_updates.last().kind, Kind::Finished);
    }

    void invalidCorrection_data() { confirmationTiming(); }

    void invalidCorrection()
    {
        QFETCH(bool, early);
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        if (!early)
            accept();
        delta("first");
        delta("second", "two");
        auto malformed = agent("two", "");
        malformed["text"] = 42;
        end("completed", {agent("one", "changed"), malformed, agent("three", "new")});
        if (early)
            accept();
        QCOMPARE(warnings.size(), 1);
        QCOMPARE(m_updates.size(), 3);
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 2);
        QCOMPARE(messages.first().text, "first");
        QCOMPARE(messages.last().text, "second");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QVERIFY(!m_stream.active());
    }

    void terminalStartAfterCompletion()
    {
        delta("partial");
        delta("unchanged", "two");
        end();
        delta("late", "two");
        accept(turn("turn", "completed", {agent("one", "corrected"), agent("three", "last")}));
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.first().kind, Kind::Accepted);
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 3);
        QCOMPARE(messages.at(0).text, "corrected");
        QCOMPARE(messages.at(1).text, "unchanged");
        QCOMPARE(messages.at(2).text, "last");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QVERIFY(!m_stream.active());
    }

    void conflictingStatus()
    {
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        end("failed", {agent("one", "early")});
        accept(turn("turn", "completed", {agent("one", "corrected")}));
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.first().text, "corrected");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QCOMPARE(m_updates.last().error, Issue::ConflictingFailure);
        QCOMPARE(warnings.size(), 1);
        QVERIFY(!m_stream.active());
    }

    void invalidConfirmationItems_data() { confirmationTiming(); }

    void invalidConfirmationItems()
    {
        QFETCH(bool, early);
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        notify("turn/completed", {{"turn", turn("other", "completed", {agent("one", "foreign")})}});
        delta("partial");
        if (early)
            end("completed", {agent("one", "final")});
        auto response = turn();
        response["items"] = QJsonObject{};
        accept(response);
        QCOMPARE(warnings.size(), 1);
        QCOMPARE(m_updates.first().kind, Kind::Accepted);
        if (!early) {
            QVERIFY(m_stream.active());
            end("completed", {agent("one", "final")});
        }
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.size(), 1);
        QCOMPARE(m_updates.at(1).messages.first().text, "final");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
        QVERIFY(!m_stream.active());
    }

    void invalidCompletionItems_data() { confirmationTiming(); }

    void invalidCompletionItems()
    {
        QFETCH(bool, early);
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        if (!early)
            accept();
        delta("keep");
        auto malformed = turn("turn", "completed");
        malformed["items"] = QJsonObject{};
        notify("turn/completed", {{"turn", malformed}}, "unrelated");
        QVERIFY(m_stream.active());
        QCOMPARE(warnings.size(), 0);
        notify("turn/completed", {{"turn", malformed}});
        if (early)
            accept();
        QCOMPARE(warnings.size(), 1);
        QVERIFY(!m_stream.active());
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.first().text, "keep");
        QCOMPARE(m_updates.last().kind, Kind::Finished);
    }

    void snapshotLimit_data()
    {
        QTest::addColumn<bool>("growFirst");
        QTest::addColumn<bool>("oversize");
        QTest::newRow("grow first") << true << false;
        QTest::newRow("shrink first") << false << false;
        QTest::newRow("too large") << false << true;
    }

    void snapshotLimit()
    {
        QFETCH(bool, growFirst);
        QFETCH(bool, oversize);
        accept();
        delta("x", "one");
        delta(QString(512 * 1024 - 1, 'y'), "two");
        const auto one = agent("one", oversize ? QString(512 * 1024, 'a') : QString("ok"));
        const auto two = agent("two", "ok");
        end("completed", growFirst ? QJsonArray{one, two} : QJsonArray{two, one});
        QVERIFY(!m_stream.active());
        QCOMPARE(m_updates.last().kind, oversize ? Kind::Unconfirmed : Kind::Finished);
        const auto &messages = m_updates.at(1).messages;
        QCOMPARE(messages.size(), 2);
        QCOMPARE(messages.first().text, oversize ? "x" : "ok");
        QCOMPARE(messages.last().text, oversize ? QString(512 * 1024 - 1, 'y') : QString("ok"));
    }

    void invalidStart_data()
    {
        QTest::addColumn<QJsonObject>("reply");
        QTest::newRow("missing") << QJsonObject{};
        QTest::newRow("empty id") << turn(" ");
        QTest::newRow("unknown state") << turn("turn", "unknown");
    }

    void invalidStart()
    {
        QFETCH(QJsonObject, reply);
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        delta("not confirmed");
        end("completed", {agent("one", "unbound")});
        accept(reply);
        QCOMPARE(warnings.count(), 1);
        QCOMPARE(m_updates.size(), 1);
        QCOMPARE(m_updates.first().kind, Kind::Unconfirmed);
        QVERIFY(!m_stream.active());
    }

    void interruptedTool_data()
    {
        QTest::addColumn<bool>("inSnapshot");
        QTest::newRow("item/completed") << false;
        QTest::newRow("turn/completed") << true;
    }

    void interruptedTool()
    {
        QFETCH(bool, inSnapshot);
        const auto tool = interruptedCall();
        accept();
        if (inSnapshot) {
            end("completed", {tool});
        } else {
            notify("item/completed", {{"turnId", "turn"}, {"item", tool}, {"completedAtMs", 1}});
            end();
        }
        const auto &result = m_updates.last().turn;
        QCOMPARE(result.status, relay::TurnStatus::Completed);
        QVERIFY(!result.items.isEmpty());
        const auto &item = result.items.last();
        QCOMPARE(item.id, "call");
        QCOMPARE(item.kind, relay::ItemKind::Tool);
        QCOMPARE(item.status, relay::ItemStatus::Interrupted);
    }

    void summaryPreservesItemOutcomes()
    {
        accept();
        const QJsonObject command{{"type", "commandExecution"}, {"id", "cmd"}, {"command", "pwd"},
                                  {"cwd", "/project"}, {"commandActions", QJsonArray{}},
                                  {"status", "declined"}};
        QJsonArray stale;
        for (auto item : {interruptedCall(), command}) {
            notify("item/completed", {{"turnId", "turn"}, {"item", item}, {"completedAtMs", 1}});
            item["status"] = "inProgress";
            stale.append(item);
        }
        auto summary = turn("turn", "completed", stale);
        summary["itemsView"] = "summary";
        notify("turn/completed", {{"turn", summary}});

        const auto &result = m_updates.last().turn;
        QCOMPARE(result.status, relay::TurnStatus::Completed);
        QCOMPARE(result.items.size(), 3);
        QCOMPARE(result.items.at(1).id, "call");
        QCOMPARE(result.items.at(1).status, relay::ItemStatus::Interrupted);
        QCOMPARE(result.items.at(2).id, "cmd");
        QCOMPARE(result.items.at(2).status, relay::ItemStatus::Declined);
    }

    void typedItems()
    {
        using enum relay::ItemKind;
        const QList<QPair<QString, relay::ItemKind>> kinds{
            {"plan", Plan}, {"fileChange", FileChange}, {"commandExecution", Command},
            {"mcpToolCall", Tool}, {"functionCallOutput", Tool}, {"future", Unknown}};
        for (const auto &[type, kind] : kinds) {
            const auto item = relay::decodeItem({{"type", type}, {"id", "item"}, {"text", "private"}},
                                                relay::ItemStatus::Completed);
            QVERIFY(item);
            QCOMPARE(item->kind, kind);
            QCOMPARE(item->id, "item");
            QVERIFY(item->text.isEmpty());
        }
        const QJsonArray content{QJsonObject{{"type", "text"}, {"text", "hello"}}};
        const auto user = relay::decodeItem({{"type", "userMessage"}, {"id", "u"}, {"content", content}},
                                            relay::ItemStatus::Completed);
        QVERIFY(user);
        QCOMPARE(user->kind, User);
        QCOMPARE(user->text, "hello");
    }

    void invalidNotifications()
    {
        QSignalSpy warnings(&m_stream, &TurnStream::invalidMessage);
        accept();
        delta("wrong", " ");
        delta("wrong", "id", " ");
        delta("wrong", "id", "turn", " ");
        notify("item/agentMessage/delta", {{"turnId", "turn"}, {"itemId", "one"}, {"delta", 1}});
        notify("item/completed", {{"turnId", "turn"}, {"item", QJsonObject{}}});
        end("inProgress");
        QCOMPARE(warnings.size(), 6);
        QVERIFY(m_stream.active());
        delta("valid");
        end();
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.first().text, "valid");
    }

    void terminal_data()
    {
        QTest::addColumn<QString>("status");
        for (const auto *status : {"failed", "interrupted", "completed"})
            QTest::newRow(status) << QString(status);
    }

    void terminal()
    {
        QFETCH(QString, status);
        auto result = turn("turn", status, {agent("answer", "last words")});
        result["error"] = QJsonObject{{"message", "private error"}};
        accept(result);
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.first().text, "last words");
        const auto last = m_updates.last();
        QCOMPARE(last.kind, Kind::Finished);
        QCOMPARE(last.error == Issue::None, status == "completed");
    }

    void staleReply()
    {
        const auto previous = m_request;
        m_stream.reset();
        begin();
        m_rpc.receive({{"id", previous}, {"result", QJsonObject{{"turn", turn("old")}}}});
        delta("old", "one", "old");
        QVERIFY(m_updates.isEmpty());
        accept();
        delta("new");
        end();
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.at(1).messages.first().text, "new");
    }

    void boundedOutput_data()
    {
        QTest::addColumn<QString>("limit");
        for (const auto *limit : {"before confirmation", "text", "items"})
            QTest::newRow(limit) << QString(limit);
    }

    void boundedOutput()
    {
        QFETCH(QString, limit);
        if (limit == "before confirmation") {
            for (int i = 0; i < 1024; ++i)
                delta("x");
        } else {
            accept();
            if (limit == "text")
                delta(QString(512 * 1024, 'x'));
            else
                for (int i = 0; i < 256; ++i)
                    delta("x", QString::number(i));
        }
        QVERIFY(m_stream.active());
        delta("x", "extra");
        QVERIFY(!m_stream.active());
        QCOMPARE(m_updates.last().kind, Kind::Unconfirmed);
        QVERIFY(m_updates.last().error != Issue::None);
    }
};

QTEST_GUILESS_MAIN(TurnTest)
#include "tst_turn.moc"
