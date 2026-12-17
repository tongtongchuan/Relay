#include "CodexConnection.h"

#include <QDir>
#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQmlComponent>
#include <QSettings>
#include <QTimer>
#include <QWindow>

#include <cstdlib>
#include <memory>

namespace {

// The window can request a picker but cannot supply an executable or a workspace.
class PathPicker final : public QObject
{
    Q_OBJECT

public:
    enum class Kind { Executable, Folder };

    PathPicker(QQmlApplicationEngine &engine, relay::CodexConnection &connection, Kind kind)
        : m_engine(engine), m_connection(connection), m_kind(kind)
    {
        using relay::CodexConnection;
        const auto signal = kind == Kind::Folder ? &CodexConnection::chooseFolder
                                                 : &CodexConnection::chooseExecutable;
        connect(&connection, signal, this, &PathPicker::open);
    }

private:
    void open()
    {
        if (m_kind == Kind::Folder && (!m_connection.connected() || m_connection.startingThread()))
            return;
        if (m_dialog && m_dialog->property("visible").toBool())
            return;
        m_generation = m_connection.generation();
        if (!m_dialog) {
            const auto type = m_kind == Kind::Folder ? "FolderPicker" : "ExecutablePicker";
            QQmlComponent component(&m_engine, "Relay", type);
            auto *window = qobject_cast<QWindow *>(m_engine.rootObjects().first());
            m_dialog.reset(
                component.createWithInitialProperties({{"parentWindow", QVariant::fromValue(window)}}));
            if (!m_dialog) {
                qWarning().noquote() << component.errorString();
                return;
            }
            // Qt Quick dialogs expose accepted() through their QML meta-objects.
            if (!connect(m_dialog.get(), SIGNAL(accepted()), this, SLOT(acceptSelection()))) {
                m_dialog.reset();
                return;
            }
        }
        QMetaObject::invokeMethod(m_dialog.get(), "open");
    }

    QQmlApplicationEngine &m_engine;
    relay::CodexConnection &m_connection;
    const Kind m_kind;
    quint64 m_generation = 0;
    std::unique_ptr<QObject> m_dialog;

private slots:
    void acceptSelection()
    {
        if (m_kind == Kind::Folder) {
            if (m_generation != m_connection.generation())
                return;
            const auto folder = m_dialog->property("selectedFolder").toUrl();
            m_connection.startThread(folder.isLocalFile() ? folder.toLocalFile() : QString{});
            return;
        }
        const auto file = m_dialog->property("selectedFile").toUrl();
        if (file.isLocalFile() && QDir::isAbsolutePath(file.toLocalFile()))
            m_connection.start(file.toLocalFile());
    }
};

} // namespace

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    app.setOrganizationName(QStringLiteral("Relay"));
    app.setApplicationName(QStringLiteral("Relay"));
    app.setWindowIcon(QIcon(QStringLiteral(":/qt/qml/Relay/qml/icons/relay.svg")));

    QSettings settings;
    relay::CodexConnection connection;
    const auto executableKey = QStringLiteral("codex/executable");
    QObject::connect(&connection, &relay::CodexConnection::changed, &settings, [&] {
        if (!connection.generation())
            return;
        if (connection.automatic()) {
            if (settings.contains(executableKey))
                settings.remove(executableKey);
        } else if (connection.connected() && settings.value(executableKey) != connection.executable()) {
            settings.setValue(executableKey, connection.executable());
        }
    });
    // Keep the event loop alive just long enough to reap our child on close.
    app.setQuitOnLastWindowClosed(false);
    QObject::connect(&app, &QGuiApplication::lastWindowClosed, &connection,
                     &relay::CodexConnection::shutdown);
    QObject::connect(&connection, &relay::CodexConnection::stopped, &app, &QCoreApplication::quit);

    QQmlApplicationEngine engine;
    engine.setInitialProperties({{"connection", QVariant::fromValue(&connection)}});
    engine.loadFromModule("Relay", "Main");
    if (engine.rootObjects().isEmpty())
        return EXIT_FAILURE;

    PathPicker executable(engine, connection, PathPicker::Kind::Executable);
    PathPicker folder(engine, connection, PathPicker::Kind::Folder);
    QTimer::singleShot(0, &connection,
                       [&] { connection.start(settings.value(executableKey).toString()); });
    return app.exec();
}

#include "main.moc"
