#include "language.h"
#include <QCoreApplication>
#include <QLibraryInfo>
#include <QLocale>
#include <QSettings>

Language::Language(bool persistent, const QString &overrideLanguage) : persistent(persistent) {
    auto language = overrideLanguage;
    if (language.isEmpty() && persistent)
        language = QSettings().value("ui/language").toString();
    apply(supports(language) ? language : "system");
}

Language::~Language() { unload(); }

bool Language::supports(const QString &language) {
    return language == "system" || language == "en" || language == "zh_CN";
}

void Language::setChoice(const QString &language) {
    if (language == preference || !supports(language))
        return;
    apply(language);
    if (persistent)
        QSettings().setValue("ui/language", language);
    emit changed();
}

void Language::unload() {
    QCoreApplication::removeTranslator(&app);
    QCoreApplication::removeTranslator(&qtQuick);
    QCoreApplication::removeTranslator(&qtBase);
}

void Language::apply(const QString &language) {
    unload();
    preference = language;
    selected = language;
    if (language == "system") {
        selected = "en";
        for (const auto &tag : QLocale::system().uiLanguages()) {
            const auto primary = tag.section('-', 0, 0).toLower();
            if (primary == "zh")
                selected = "zh_CN";
            if (primary == "en" || primary == "zh")
                break;
        }
    }
    if (selected == "zh_CN") {
        const auto path = QLibraryInfo::path(QLibraryInfo::TranslationsPath);
        if (qtBase.load("qtbase_zh_CN", path))
            QCoreApplication::installTranslator(&qtBase);
        if (qtQuick.load("qtdeclarative_zh_CN", path))
            QCoreApplication::installTranslator(&qtQuick);
        if (!app.load(":/i18n/relay_zh_CN.qm"))
            qFatal("Missing Relay Simplified Chinese translations");
        QCoreApplication::installTranslator(&app);
    }
}
