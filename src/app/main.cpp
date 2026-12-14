#include "instance.h"
#include "ui.h"
#include <QCommandLineParser>
#include <QDir>
#include <QStandardPaths>
#include <QTimer>

namespace {
void options(QCommandLineParser &parser) {
    parser.addHelpOption();
    parser.addVersionOption();
    parser.addOption({"demo", QCoreApplication::translate("Relay", "使用独立的内存演示工作区。")});
    parser.addOption({"snapshot", QCoreApplication::translate("Relay", "保存演示窗口为 PNG 图片后退出。"), "file"});
    parser.addOption({"size", QCoreApplication::translate("Relay", "窗口逻辑像素尺寸，例如 1280x800。"), "widthxheight"});
    parser.addOption({{"l", "language"}, QCoreApplication::translate("Relay", "指定界面语言（system、zh_CN 或 en）。"), "locale"});
    parser.addPositionalArgument("folder", QCoreApplication::translate("Relay", "打开本地项目。"), "[folder]");
}
}

int main(int argc, char **argv) {
    QCoreApplication::setOrganizationName("Relay");
    QCoreApplication::setApplicationName("Relay");
    QCoreApplication::setApplicationVersion(RELAY_VERSION);
#ifdef Q_OS_LINUX
    // Qt registers with the portal during construction. A portable copy has
    // no installed desktop entry for the portal to look up.
    if (!QStandardPaths::locate(QStandardPaths::GenericDataLocation,
                                "applications/dev.relay.workbench.desktop").isEmpty())
        QGuiApplication::setDesktopFileName("dev.relay.workbench");
#endif
    QGuiApplication app(argc, argv);

    // Resolve the locale before Qt formats help and parse errors.
    QCommandLineParser probe;
    options(probe);
    probe.parse(app.arguments());
    const bool persistent = !probe.isSet("demo") && !probe.isSet("snapshot");
    Language language(persistent, probe.value("language"));
    QCommandLineParser parser;
    options(parser);
    parser.process(app);
    const auto size = parser.value("size").split('x');
    const auto args = parser.positionalArguments();
    if ((parser.isSet("language") && !Language::supports(parser.value("language"))) ||
        (parser.isSet("size") && (size.size() != 2 || size[0].toInt() < 1 || size[1].toInt() < 1)) ||
        args.size() > 1) {
        parser.showHelp(2);
    }
    QString folder;
    if (!args.isEmpty() && !parser.isSet("snapshot")) {
        const QFileInfo project(args.first());
        if (!project.isDir() || !project.isReadable()) {
            qCritical().noquote() << QCoreApplication::translate("Relay", "无法打开项目文件夹。") << args.first();
            return 2;
        }
        folder = project.absoluteFilePath();
    }
    QString database = ":memory:";
    std::unique_ptr<Instance> instance;
    if (persistent) {
        QDir data(QStandardPaths::writableLocation(QStandardPaths::AppLocalDataLocation));
        if (!data.mkpath(".")) {
            qCritical().noquote() << QCoreApplication::translate("Relay", "无法创建数据目录。") << data.absolutePath();
            return 1;
        }
        database = QDir(data.canonicalPath()).filePath("workspace.sqlite");
        instance = std::make_unique<Instance>(database);
        switch (instance->start(folder)) {
        case Instance::Start::Primary: break;
        case Instance::Start::Forwarded: return 0;
        case Instance::Start::Unavailable:
            qCritical().noquote() << QCoreApplication::translate("Relay", "无法访问工作区，请检查目录权限或已打开的 Relay 窗口。");
            return 1;
        }
    }

    try {
        setupUi();
        Workbench desk(database);
        if (!folder.isEmpty())
            desk.openProject(QUrl::fromLocalFile(folder));
        QQmlApplicationEngine engine;
        loadUi(engine, desk, language);
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().value(0));
        if (!window)
            return 1;
        if (instance) {
            QObject::connect(instance.get(), &Instance::activate, window, [window](const QString &path) {
                if (window->visibility() == QWindow::Minimized)
                    window->showNormal();
                window->requestActivate();
                if (!path.isEmpty())
                    window->setProperty("requestedProject", QUrl::fromLocalFile(path));
            });
            if (!parser.isSet("size")) {
                restoreLayout(*window);
                QObject::connect(&app, &QCoreApplication::aboutToQuit, window, [window] { saveLayout(*window); });
            }
        }
        if (parser.isSet("size"))
            window->resize(size[0].toInt(), size[1].toInt());
        if (parser.isSet("snapshot")) {
            QTimer::singleShot(600, window, [&] {
                app.exit(window->grabWindow().save(parser.value("snapshot")) ? 0 : 1);
            });
        }
        return app.exec();
    } catch (const std::exception &e) {
        qCritical() << e.what();
        return 1;
    }
}
