#include "Approval.h"
#include "Turn.h"

#include <QTest>

using namespace relay;

namespace {

constexpr auto Running = ItemStatus::Running;
constexpr auto Done = ItemStatus::Completed;
using Type = TurnEvent::Type;
using Kind = TurnUpdate::Kind;
const TurnSource source{{7, 3}, 45, "thread", 8};

TurnEvent delta(const QString &id, const QString &text)
{
    return {Type::Delta, "turn", {{id, ItemKind::Agent, Running, text}}};
}

TurnEvent snapshot(QList<TurnItem> items = {}, TurnStatus status = TurnStatus::InProgress)
{
    return {Type::Snapshot, "turn", std::move(items), status, true};
}

} // namespace

class CoreTest : public QObject
{
    Q_OBJECT

    Turn m_turn;
    QList<TurnUpdate> m_updates;

private slots:
    void initTestCase()
    {
        connect(&m_turn, &Turn::updated, this, [this](const TurnUpdate &update) {
            QCOMPARE(update.turn.source, source);
            if (!m_updates.isEmpty())
                QVERIFY(update.turn.revision > m_updates.last().turn.revision);
            m_updates.append(update);
        });
    }

    void init()
    {
        m_updates.clear();
        m_turn.begin(source);
    }

    void cleanup() { m_turn.reset(); }

    void attribution()
    {
        const QList<TurnSource> other{
            {{8, 3}, 45, "thread", 8}, {{7, 2}, 45, "thread", 8}, {{7, 3}, 46, "thread", 8},
            {{7, 3}, 45, "other", 8}, {{7, 3}, 45, "thread", 7}};
        for (const auto &stale : other) {
            m_turn.confirm(stale, snapshot());
            m_turn.reject(stale, Issue::SendRejected);
            m_turn.receive(stale, delta("a", "foreign"));
        }
        auto old = delta("a", "old");
        old.turnId = "old";
        m_turn.receive(source, old);
        m_turn.receive(source, delta("a", "first"));
        QVERIFY(m_updates.isEmpty());
        m_turn.confirm(source, snapshot());
        for (const auto &stale : other)
            m_turn.receive(stale, snapshot({}, TurnStatus::Failed));
        m_turn.receive(source, old);
        m_turn.receive(source, delta("a", " second"));
        m_turn.receive(source, snapshot({}, TurnStatus::Completed));
        QCOMPARE(m_updates.size(), 3);
        QCOMPARE(m_updates.first().kind, Kind::Accepted);
        QCOMPARE(m_updates.at(1).messages.first().text, "first second");
        QCOMPARE(m_updates.last().turn.id, "turn");
        QCOMPARE(m_updates.last().turn.status, TurnStatus::Completed);
        m_turn.receive(source, delta("a", "too late"));
        m_turn.flush();
        QCOMPARE(m_updates.size(), 3);
    }

    void mixedEarlyCompletion()
    {
        m_turn.receive(source, delta("answer", "partial"));
        m_turn.receive(source, snapshot({{"u", ItemKind::User, Done},
                                         {"cmd", ItemKind::Command, ItemStatus::Declined},
                                         {"tool", ItemKind::Tool, Done},
                                         {"future", ItemKind::Unknown, Done},
                                         {"answer", ItemKind::Agent, Done, "final"}},
                                        TurnStatus::Completed));
        m_turn.confirm(source, snapshot({{"answer", ItemKind::Agent, Running, "stale"},
                                         {"cmd", ItemKind::Command, Done}}));
        QCOMPARE(m_updates.size(), 3);
        const auto &change = m_updates.at(1);
        QCOMPARE(change.messages.size(), 1);
        QCOMPARE(change.messages.first().text, "final");
        const auto &items = m_updates.last().turn.items;
        QCOMPARE(items.size(), 5);
        QCOMPARE(items.first().id, "u");
        QCOMPARE(items.at(1).status, ItemStatus::Declined);
        QCOMPARE(items.at(2).kind, ItemKind::Tool);
        QCOMPARE(items.at(3).id, "future");
        QCOMPARE(items.at(3).kind, ItemKind::Unknown);
        QCOMPARE(items.last().kind, ItemKind::Agent);
        QCOMPARE(items.last().revision, 2);
        QCOMPARE(m_updates.last().turn.status, TurnStatus::Completed);
    }

    void correctionsAndOrder_data()
    {
        QTest::addColumn<bool>("terminal");
        QTest::addColumn<bool>("full");
        QTest::addColumn<bool>("coversAll");
        QTest::newRow("summary") << true << false << true;
        QTest::newRow("incomplete") << true << true << false;
        QTest::newRow("authoritative") << true << true << true;
        QTest::newRow("earlier progress") << false << true << true;
        QTest::newRow("earlier partial") << false << false << false;
    }

    void correctionsAndOrder()
    {
        QFETCH(bool, terminal);
        QFETCH(bool, full);
        QFETCH(bool, coversAll);
        m_turn.receive(source, delta("b", "b"));
        m_turn.receive(source, snapshot({{"a", ItemKind::Agent, Done, "A"},
                                         {"b", ItemKind::Agent, Done, "B"}}, TurnStatus::Completed));
        const auto state = terminal ? Done : Running;
        auto ack = snapshot({{"b", ItemKind::Agent, state, "B*"}, {"c", ItemKind::Agent, state, "C"}},
                            terminal ? TurnStatus::Completed : TurnStatus::InProgress);
        if (coversAll)
            ack.items.append({"a", ItemKind::Agent, state, "A"});
        ack.full = full;
        m_turn.confirm(source, ack);
        QStringList text;
        for (const auto &change : m_updates.at(1).messages)
            text.append(change.text);
        const bool reorder = terminal && full && coversAll;
        const QStringList original{"A", terminal ? "B*" : "B", "C"};
        QCOMPARE(text, reorder ? QStringList({"B*", "C", "A"}) : original);
        QCOMPARE(m_updates.last().kind, Kind::Finished);
    }

    void partialSnapshotCannotEraseText_data()
    {
        QTest::addColumn<bool>("full");
        QTest::newRow("summary") << false;
        QTest::newRow("incomplete full") << true;
    }

    void partialSnapshotCannotEraseText()
    {
        QFETCH(bool, full);
        m_turn.confirm(source, snapshot());
        m_turn.receive(source, delta("a", "visible"));
        if (full)
            m_turn.receive(source, {Type::Final, "turn", {{"cmd", ItemKind::Command, Done}}});
        auto completion = snapshot({{"a", ItemKind::Agent, Done}}, TurnStatus::Completed);
        completion.full = full;
        m_turn.receive(source, completion);
        QCOMPARE(m_updates.at(1).messages.first().text, "visible");
        QCOMPARE(m_turn.phase(), TurnPhase::Idle);
    }

    void conflictingItems_data()
    {
        QTest::addColumn<bool>("duplicate");
        QTest::newRow("changed type") << false;
        QTest::newRow("duplicate ID") << true;
    }

    void conflictingItems()
    {
        QFETCH(bool, duplicate);
        int invalid = 0;
        QObject observer;
        connect(&m_turn, &Turn::invalidMessage, &observer, [&] { ++invalid; });
        m_turn.confirm(source, snapshot());
        m_turn.receive(source, delta("a", "first"));
        m_turn.receive(source, delta("b", "second"));
        const auto conflict = duplicate ? TurnItem{"a", ItemKind::Agent, Done, "duplicate"}
                                        : TurnItem{"b", ItemKind::Command, Done};
        m_turn.receive(source, snapshot({{"a", ItemKind::Agent, Done, "wrong"}, conflict},
                                        TurnStatus::Completed));
        QCOMPARE(invalid, 1);
        QCOMPARE(m_updates.last().turn.status, TurnStatus::Completed);
        const auto &batch = m_updates.at(1);
        QCOMPARE(batch.messages.size(), 2);
        QCOMPARE(batch.messages.first().text, "first");
        QCOMPARE(batch.messages.last().text, "second");
        QVERIFY(batch.replyOrder.isEmpty());
    }

    void timeoutBlocksWorker()
    {
        QCOMPARE(m_turn.phase(), TurnPhase::Sending);
        m_turn.reject(source, Issue::SendTimeout);
        QCOMPARE(m_turn.phase(), TurnPhase::Unconfirmed);
        QCOMPARE(m_updates.size(), 1);
        m_turn.confirm(source, snapshot());
        QCOMPARE(m_updates.size(), 1);
        m_turn.reset();
        QCOMPARE(m_turn.phase(), TurnPhase::Idle);
    }

    void permissions()
    {
        SessionState state;
        state.connection = source.connection;
        state.phase = SessionState::Phase::Ready;
        state.thread = {"thread", "/project", "local", "model", source.chat};
        state.account = Account::ChatGPT;
        state.accountReady = true;
        const SendMessage send{source.connection, 8, state.thread, 0, "hello"};
        QCOMPARE(checkSubmission(state, send, false, TurnPhase::Idle), Issue::None);
        for (const auto phase : {TurnPhase::Sending, TurnPhase::Running}) {
            const auto actions = state.actions(false, phase);
            QVERIFY(!actions.canSend() && !actions.canOpenProject);
        }
        QVERIFY(!state.actions(true, TurnPhase::Idle).canSend());
        QCOMPARE(state.actions(false, TurnPhase::Unconfirmed).composer, ComposerState::NewChatRequired);
        state.thread.modelName.reset();
        QCOMPARE(checkSubmission(state, send, false, TurnPhase::Idle), Issue::TargetChanged);
        ++state.accountRevision;
        QCOMPARE(checkSubmission(state, send, false, TurnPhase::Idle), Issue::AccountChanged);
        ++state.connection.generation;
        QCOMPARE(checkSubmission(state, send, false, TurnPhase::Idle), Issue::ChatUnavailable);
        state.accountReady = false;
        QCOMPARE(state.actions(false, TurnPhase::Idle).composer, ComposerState::SignIn);
        state.account = Account::Checking;
        QCOMPARE(state.actions(false, TurnPhase::Idle).composer, ComposerState::CheckingAccount);
        QCOMPARE(Approval{ApprovalKind::Command}.decision(), Decision::Decline);
        QCOMPARE((Approval{ApprovalKind::Command, false, false}.decision()), Decision::Unsupported);
    }

    void diagnostics()
    {
        Diagnostics log;
        for (int i = 0; i < 10000; ++i) {
            log.record(Diagnostic::InvalidTurn);
            log.record(Diagnostic::Stderr, 8);
        }
        QCOMPARE(log.entries.size(), 2);
        QCOMPARE(log.entries.first().count, 10000);
        QCOMPARE(log.stderrBytes, 80000);
    }
};

QTEST_APPLESS_MAIN(CoreTest)
#include "tst_core.moc"
