#include "ui.h"

#include <QFontDatabase>
#include <QGuiApplication>
#include <QQuickStyle>
#include <QQmlApplicationEngine>
#include <QStyleHints>
#include <QIcon>
#include <QQuickWindow>
#include <QScreen>
#include <QSettings>

void setupUi() {
    QQuickStyle::setStyle("Basic");
    QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Light);
    for (const auto font : {"Inter-Regular", "Inter-SemiBold", "JetBrainsMono-Regular",
                            "NotoSansSC-Regular", "NotoSansSC-SemiBold", "lucide"}) {
        if (QFontDatabase::addApplicationFont(QStringLiteral(":/assets/fonts/%1.ttf").arg(font)) < 0)
            qWarning().noquote() << QCoreApplication::translate("Relay", "Could not load font %1.").arg(font);
    }
    for (auto script : {QChar::Script_Han, QChar::Script_Common})
        QFontDatabase::setApplicationFallbackFontFamilies(script, {"Noto Sans SC"});
    QFont base({"Inter", "Noto Sans SC"});
    base.setPixelSize(14);
    base.setHintingPreference(QFont::PreferNoHinting);
    QGuiApplication::setFont(base);
    QGuiApplication::setWindowIcon(QIcon(":/assets/relay.svg"));
}

void loadUi(QQmlApplicationEngine &engine, Workbench &desk, Language &language) {
    QObject::connect(&language, &Language::changed, &engine, &QQmlEngine::retranslate);
    QObject::connect(&language, &Language::changed, &desk, &Workbench::retranslate);
    engine.setInitialProperties({{"desk", QVariant::fromValue(&desk)},
                                 {"language", QVariant::fromValue(&language)}});
    engine.load(QUrl("qrc:/ui/Main.qml"));
}

void loadStartupError(QQmlApplicationEngine &engine, const QString &message) {
    engine.setInitialProperties({{"message", message}});
    engine.load(QUrl("qrc:/ui/StartupError.qml"));
}

// Persist logical dimensions only. The window manager chooses a visible position
// on the current screen, including after a monitor or scale factor changes.
void restoreLayout(QQuickWindow &window) {
    QSettings prefs;
    prefs.beginGroup("layout");
    const auto saved = prefs.value("size").toSize();
    if (saved.isValid() && window.screen())
        window.resize(saved.boundedTo(window.screen()->availableSize()).expandedTo(window.minimumSize()));
    window.setProperty("sideWidth", qBound(218, prefs.value("sideWidth", 272).toInt(), 390));
    window.setProperty("reviewWidth", qBound(264, prefs.value("reviewWidth", 322).toInt(), 530));
    window.setProperty("groupByProject", prefs.value("groupByProject", false));
    if (!window.property("narrow").toBool())
        window.setProperty("sideOpen", prefs.value("sideOpen", true));
    if (!window.property("compact").toBool())
        window.setProperty("reviewOpen", prefs.value("reviewOpen", true));
    if (prefs.value("maximized").toBool())
        window.setWindowState(Qt::WindowMaximized);
}

void saveLayout(const QQuickWindow &window) {
    QSettings prefs;
    prefs.beginGroup("layout");
    if (window.windowState() == Qt::WindowNoState)
        prefs.setValue("size", window.size());
    prefs.setValue("maximized", window.windowState() == Qt::WindowMaximized);
    for (const auto *name : {"groupByProject", "sideWidth", "reviewWidth"})
        prefs.setValue(name, window.property(name));
    if (!window.property("narrow").toBool())
        prefs.setValue("sideOpen", window.property("sideOpen"));
    if (!window.property("compact").toBool())
        prefs.setValue("reviewOpen", window.property("reviewOpen"));
}
