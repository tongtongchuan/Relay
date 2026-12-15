#include "instance.h"
#include "ui.h"
#include <QCommandLineParser>
#include <QDir>
#include <QStandardPaths>
#include <QTimer>

namespace {
// Supply the --help-all wording missing from the Qt 6.10 Chinese catalog.
[[maybe_unused]] constexpr auto helpAll =
    QT_TRANSLATE_NOOP("QCommandLineParser", "Displays help, including generic Qt options.");

void options(QCommandLineParser &parser) {
    parser.addHelpOption();
    parser.addVersionOption();
    parser.addOption({"snapshot", QCoreApplication::translate("Relay", "Save the welcome screen as a PNG and exit."),
                      "file"});
    parser.addOption({"size", QCoreApplication::translate("Relay", "Set the window size in logical pixels, for example 1280x800."),
                      "widthxheight"});
    parser.addOption({{"l", "language"}, QCoreApplication::translate("Relay", "Override the UI language (system, zh_CN or en)."),
                      "locale"});
    parser.addPositionalArgument("folder", QCoreApplication::translate("Relay", "Open a folder as a workspace."), "[folder]");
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
    const bool persistent = !probe.isSet("snapshot");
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
        const QFileInfo directory(args.first());
        if (!directory.isDir() || !directory.isReadable()) {
            qCritical().noquote() << QCoreApplication::translate("Relay", "Could not open the folder “%1”.")
                                         .arg(args.first());
            return 2;
        }
        folder = directory.absoluteFilePath();
    }
    QString database = ":memory:";
    std::unique_ptr<Instance> instance;
    if (persistent) {
        QDir data(QStandardPaths::writableLocation(QStandardPaths::AppLocalDataLocation));
        if (!data.mkpath(".")) {
            qCritical().noquote() << QCoreApplication::translate("Relay", "Cannot create the data directory “%1”.")
                                         .arg(data.absolutePath());
            return 1;
        }
        database = QDir(data.canonicalPath()).filePath("workspace.sqlite");
        instance = std::make_unique<Instance>(database);
        switch (instance->start(folder)) {
        case Instance::Start::Primary: break;
        case Instance::Start::Forwarded: return 0;
        case Instance::Start::Unavailable:
            qCritical().noquote() << QCoreApplication::translate("Relay", "Cannot open the workspace. Check directory permissions or the existing Relay window.");
            return 1;
        }
    }

    try {
        setupUi();
        Workbench desk(database);
        if (!folder.isEmpty())
            desk.openWorkspace(QUrl::fromLocalFile(folder));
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
                    window->setProperty("requestedFolder", QUrl::fromLocalFile(path));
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
        const auto message = QString::fromUtf8(e.what());
        qCritical().noquote() << message;
        // There is no workbench to handle launches while the error window is open.
        instance.reset();
        const auto platform = QGuiApplication::platformName();
        if (persistent && platform != "offscreen" && platform != "minimal") {
            QQmlApplicationEngine engine;
            loadStartupError(engine, message);
            if (!engine.rootObjects().isEmpty())
                app.exec();
        }
        return 1;
    }
}
