#include "WorkspaceModel.h"

#include <QAbstractItemModelTester>
#include <QQmlApplicationEngine>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSignalSpy>
#include <QTest>
#include <QTranslator>

using namespace relay;

class PresentationTest : public QObject
{
    Q_OBJECT

private slots:
    void boundedTranscript_data()
    {
        QTest::addColumn<int>("turns");
        QTest::addColumn<int>("length");
        QTest::newRow("many tiny messages") << 5000 << 1;
        QTest::newRow("long replies") << 10 << 524288;
    }

    void boundedTranscript()
    {
        QFETCH(int, turns);
        QFETCH(int, length);
        MessageModel model;
        QSignalSpy removed(&model, &QAbstractItemModel::rowsRemoved);
        for (int i = 0; i < turns; ++i) {
            model.beginTurn(QString::number(i));
            model.updateReplies({{"id", QString(length, 'a')}});
        }
        QVERIFY(!removed.isEmpty());
        QVERIFY(model.rowCount() <= 8192);
        QVERIFY(model.index(0, 0).data(MessageModel::FromUser).toBool());
        qsizetype total = 0;
        QString latestPrompt;
        QString latestReply;
        for (int i = 0; i < model.rowCount(); ++i) {
            const auto index = model.index(i);
            const auto text = index.data(MessageModel::Body).toString();
            total += text.size();
            if (index.data(MessageModel::FromUser).toBool()) {
                latestPrompt = text;
                latestReply.clear();
            } else {
                latestReply += text;
            }
        }
        QVERIFY(total <= 4 * 1024 * 1024);
        QCOMPARE(latestPrompt, QString::number(turns - 1));
        QCOMPARE(latestReply, QString(length, 'a'));
        model.updateReplies({{"id", "shorter"}});
        QCOMPARE(model.index(model.rowCount() - 1).data(MessageModel::Body), "shorter");
        QVERIFY(model.historyTrimmed());
        model.clear();
        QVERIFY(!model.historyTrimmed());
    }

    void reorderBlocks()
    {
        MessageModel model;
        QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
        model.beginTurn("old");
        model.updateReplies({{"a", "previous reply"}});
        model.beginTurn(QString(3000, 'q'));
        model.updateReplies({{"a", "A"}, {"b", QString(2049, 'B')}, {"c", "C"}});
        const QPersistentModelIndex original = model.index(4);
        model.updateReplies({}, {"c", "b", "a"});
        QCOMPARE(original.row(), 7);
        QCOMPARE(model.index(1).data(MessageModel::Body), "previous reply");
        QCOMPARE(model.index(4).data(MessageModel::Body), "C");
        QCOMPARE(model.index(6).data(MessageModel::Body), "B");
        QCOMPARE(model.index(7).data(MessageModel::Body), "A");
        model.updateReplies({{"b", "shorter"}, {"a", "!", true}});
        QCOMPARE(original.row(), 6);
        QCOMPARE(model.index(5).data(MessageModel::Body), "shorter");
        QCOMPARE(model.index(6).data(MessageModel::Body), "A!");
    }

    void graphemeBlocks_data()
    {
        QTest::addColumn<QString>("cluster");
        QTest::addColumn<int>("split");
        QTest::newRow("accent") << QStringLiteral("e\u0301") << 1;
        QTest::newRow("space with mark") << QStringLiteral(" \u0301") << 1;
        QTest::newRow("joined emoji") << QStringLiteral("👩‍💻") << 3;
        QTest::newRow("flag") << QStringLiteral("🇸🇬") << 2;
        QTest::newRow("line ending") << QStringLiteral("\r\n") << 1;
    }

    void graphemeBlocks()
    {
        QFETCH(QString, cluster);
        QFETCH(int, split);
        MessageModel model;
        const QString prefix(2048 - split, 'x');
        model.beginTurn(prefix + cluster + "!");
        model.updateReplies({{"id", prefix + cluster.left(split)}});
        model.updateReplies({{"id", cluster.mid(split) + "!", true}});
        QCOMPARE(model.rowCount(), 4);
        for (int i : {0, 2}) {
            QCOMPARE(model.index(i).data(MessageModel::Body).toString().size(), prefix.size());
            QCOMPARE(model.index(i + 1).data(MessageModel::Body), cluster + "!");
        }
    }

    void oversizedGrapheme()
    {
        const auto cluster = QStringLiteral("e") + QString(5000, QChar(0x0301));
        MessageModel model;
        model.beginTurn(cluster);
        QCOMPARE(model.rowCount(), 3);
        QString text;
        for (int i = 0; i < model.rowCount(); ++i) {
            const auto block = model.index(i).data(MessageModel::Body).toString();
            QVERIFY(block.size() <= 2048 && block.isValidUtf16());
            text += block;
        }
        QCOMPARE(text, cluster);
    }

    void changedRoles()
    {
        MessageModel model;
        model.beginTurn("prompt");
        const QString full(2048, 'x');
        model.updateReplies({{"id", "old"}});
        QSignalSpy changed(&model, &QAbstractItemModel::dataChanged);
        model.updateReplies({{"id", full}});
        QCOMPARE(changed.size(), 1);
        QCOMPARE(changed.takeFirst().last().value<QList<int>>(), QList<int>{MessageModel::Body});
        model.updateReplies({{"id", "tail", true}});
        QCOMPARE(changed.size(), 1);
        QCOMPARE(changed.takeFirst().last().value<QList<int>>(), QList<int>{MessageModel::HasMore});
        model.updateReplies({{"id", "shorter"}});
        QCOMPARE(changed.size(), 1);
        QCOMPARE(changed.takeFirst().last().value<QList<int>>(),
                 (QList<int>{MessageModel::Body, MessageModel::HasMore}));
        model.updateReplies({{"id", "shorter"}});
        QVERIFY(changed.isEmpty());
    }

    void longText()
    {
        MessageModel model;
        QAbstractItemModelTester tester(&model, QAbstractItemModelTester::FailureReportingMode::QtTest);
        model.beginTurn("prompt");
        model.updateReplies({{"one", "short"}});
        model.updateReplies({{"two", "other"}});
        const auto text = (QString(2047, 'a') + QStringLiteral("🌱中文\n")).repeated(120);
        model.updateReplies({{"one", text}});
        model.updateReplies({{"two", "changed"}});
        QString reply;
        for (int i = 1; i < model.rowCount() - 1; ++i) {
            const auto block = model.index(i).data(MessageModel::Body).toString();
            QVERIFY(block.size() <= 2048);
            QVERIFY(block.isValidUtf16());
            reply += block;
        }
        QCOMPARE(reply, text);
        model.updateReplies({{"one", "final"}});
        QCOMPARE(model.rowCount(), 3);
        QCOMPARE(model.index(1).data(MessageModel::Body), "final");
        model.updateReplies({{"two", "still here"}});
        QCOMPARE(model.index(2).data(MessageModel::Body), "still here");
    }

    void retainAndTrimSlots()
    {
        MessageModel model;
        for (int i = 0; i < 40; ++i) {
            TurnIndex turn{{{1, 1}, 1, "thread", quint64(i + 1)}, QString::number(i),
                           TurnStatus::Completed, 2, {}};
            for (int n = 0; n < 256; ++n)
                turn.items.append({QString::number(n), ItemKind::Unknown, ItemStatus::Completed, 1});
            model.beginTurn(turn.id, turn);
        }
        QCOMPARE(model.turns().size(), 32);
        QCOMPARE(model.turns().first().id, "8");
        QCOMPARE(model.rowCount(), 32);
        QCOMPARE(model.index(0).data(MessageModel::Body).toString(), "8");
        model.clear();
        QVERIFY(model.turns().isEmpty());
    }

    void staleUpdates()
    {
        WorkspaceModel model(7);
        model.start();
        SessionState state;
        state.connection = {7, 1};
        state.phase = SessionState::Phase::Ready;
        state.account = Account::ApiKey;
        state.accountReady = true;
        state.thread = {"thread", "/tmp", "p", "m", 5};
        model.applyState(state);
        QVERIFY(model.sendMessage("draft"));
        QSignalSpy accepted(&model, &WorkspaceModel::messageAccepted);
        TurnIndex index{{{7, 1}, 5, "thread", 1}, "turn", TurnStatus::InProgress, 1, {}};
        auto stale = index;
        stale.source.connection.generation = 0;
        model.applyTurnUpdate({stale, TurnUpdate::Kind::Accepted});
        stale = index;
        stale.source.chat = 6;
        model.applyTurnUpdate({stale, TurnUpdate::Kind::Accepted});
        QVERIFY(model.sending() && accepted.isEmpty());
        model.showApproval(state.connection, Issue::Declined, {"thread", "other", "cmd"});
        QVERIFY(!model.approvalDeclined());
        model.applyTurnUpdate({index, TurnUpdate::Kind::Accepted});
        model.applyTurnUpdate({index, TurnUpdate::Kind::Accepted});
        QCOMPARE(accepted.size(), 1);
        QVERIFY(!model.approvalDeclined());
        model.showApproval(state.connection, Issue::Declined, {"thread", "other", "cmd"});
        QVERIFY(!model.approvalDeclined());
        model.showApproval(state.connection, Issue::Declined, {"thread", "turn", "cmd"});
        QVERIFY(model.approvalDeclined());
        index.revision = 3;
        model.applyTurnUpdate({index, TurnUpdate::Kind::Streaming, {{"a", "visible"}}});
        index.revision = 2;
        model.applyTurnUpdate({index, TurnUpdate::Kind::Streaming, {{"a", "stale"}}});
        index.id = "other";
        index.revision = 4;
        model.applyTurnUpdate({index, TurnUpdate::Kind::Finished});
        QCOMPARE(model.messages()->rowCount(), 2);
        QCOMPARE(model.messages()->index(1, 0).data(MessageModel::Body), "visible");
        QVERIFY(model.turnActive());
    }

    void noticesAndTranslation()
    {
        class Translator final : public QTranslator
        {
        public:
            bool isEmpty() const override { return false; }
            QString translate(const char *, const char *source, const char *, int) const override
            {
                if (qstrcmp(source, "Dismiss") == 0)
                    return QStringLiteral("关闭");
                if (qstrcmp(source, "Unknown model") == 0)
                    return QStringLiteral("未知模型");
                if (qstrcmp(source, "The denial was not sent to Codex. Relay disconnected.") == 0)
                    return QStringLiteral("未送达");
                return {};
            }
        } translator;

        WorkspaceModel model(2);
        model.start();
        SessionState state;
        state.connection = {2, 1};
        state.phase = SessionState::Phase::Ready;
        state.account = Account::ChatGPT;
        state.accountReady = true;
        state.thread = {"thread", "/test", "provider", std::nullopt, 9};
        model.applyState(state);
        model.showApproval(state.connection, Issue::Declined, {"unrelated", "turn", "item"});
        QVERIFY(!model.approvalDeclined());
        model.showApproval(state.connection, Issue::Declined, {"thread", "turn", "item"});
        QQmlApplicationEngine engine;
        engine.setInitialProperties({{"connection", QVariant::fromValue(&model)}});
        engine.load(QUrl::fromLocalFile(QFINDTESTDATA("../qml/Main.qml")));
        QCOMPARE(engine.rootObjects().size(), 1);
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        QVERIFY(window && QTest::qWaitForWindowExposed(window));
        auto *dismiss = window->findChild<QQuickItem *>("dismissApproval");
        auto *notice = window->findChild<QQuickItem *>("approvalNotice");
        auto *draft = window->findChild<QQuickItem *>("draft");
        auto *status = window->findChild<QQuickItem *>("draftStatus");
        QVERIFY(dismiss && notice && draft && status);
        QTRY_VERIFY(draft->hasActiveFocus());
        QVERIFY(model.canSend());
        QCOMPARE(status->property("text").toString(), QStringLiteral("Read-only · provider / Unknown model"));
        const auto center = [dismiss] {
            return dismiss->mapToScene(dismiss->boundingRect().center()).toPoint();
        };
        const auto pos = center();
        QTest::mousePress(window, Qt::LeftButton, Qt::NoModifier, pos);
        QVERIFY(dismiss->property("pressed").toBool());
        model.showApproval(state.connection, Issue::DenialNotSent, {});
        QTest::mouseRelease(window, Qt::LeftButton, Qt::NoModifier, pos);
        QVERIFY(!dismiss->property("pressed").toBool());
        QVERIFY(model.approvalNotSent() && notice->isVisible());
        model.showApproval({2, 0}, Issue::Declined, {"thread", "turn", "item"});
        QVERIFY(model.approvalNotSent());
        draft->forceActiveFocus();
        QVERIFY(QCoreApplication::installTranslator(&translator));
        engine.retranslate();
        QTRY_COMPARE(dismiss->property("text").toString(), QStringLiteral("关闭"));
        QCOMPARE(notice->property("text").toString(), QStringLiteral("未送达"));
        QVERIFY(status->property("text").toString().contains(QStringLiteral("未知模型")));
        QVERIFY(draft->hasActiveFocus() && model.canSend() && model.noticeError());
        QTest::mouseClick(window, Qt::LeftButton, Qt::NoModifier, center());
        QTRY_VERIFY(!notice->isVisible());
        QVERIFY(draft->hasActiveFocus() && model.canSend());
        QList<SendMessage> submitted;
        connect(&model, &WorkspaceModel::command, this, [&](const Command &command) {
            submitted.append(std::get<SendMessage>(command));
        });
        QTest::keyClick(window, Qt::Key_X);
        QTest::keyClick(window, Qt::Key_Return);
        QCOMPARE(submitted.size(), 1);
        QCOMPARE(submitted.first().target, state.thread);
        QCOMPARE(submitted.first().text, "x");
        QVERIFY(QCoreApplication::removeTranslator(&translator));
        QVERIFY(model.sending() && !model.canOpenProject());
    }
};

QTEST_MAIN(PresentationTest)
#include "tst_presentation.moc"
