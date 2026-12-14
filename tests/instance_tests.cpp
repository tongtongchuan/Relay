#include "app/instance.h"

#include <QCoreApplication>
#include <QProcess>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>

class InstanceTests final : public QObject {
    Q_OBJECT
private slots:
    void activationAndHandover() {
        QTemporaryDir root;
        QVERIFY(root.isValid());
        const auto file = root.filePath("工作 区.sqlite");
        {
            Instance owner(file);
            QCOMPARE(owner.start({}), Instance::Start::Primary);
            QSignalSpy shown(&owner, &Instance::activate);
            Instance separate(root.filePath("other.sqlite"));
            QCOMPARE(separate.start({}), Instance::Start::Primary);

            for (const auto &path : {root.filePath("Atlas 商城"), QString()}) {
                QProcess child;
                child.start(QCoreApplication::applicationFilePath(), {"--forward", file, path});
                QVERIFY(child.waitForStarted());
                QTRY_COMPARE(shown.size(), 1);
                QCOMPARE(shown.takeFirst().first().toString(), path);
                QTRY_COMPARE(child.state(), QProcess::NotRunning);
                QCOMPARE(child.exitStatus(), QProcess::NormalExit);
                QCOMPARE(child.exitCode(), 0);
            }
        }
        Instance next(file);
        QCOMPARE(next.start({}), Instance::Start::Primary);
    }
};

int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    const auto args = app.arguments();
    if (args.size() == 4 && args.at(1) == "--forward") {
        Instance instance(args.at(2));
        return instance.start(args.at(3)) == Instance::Start::Forwarded ? 0 : 1;
    }
    InstanceTests tests;
    return QTest::qExec(&tests, argc, argv);
}

#include "instance_tests.moc"
