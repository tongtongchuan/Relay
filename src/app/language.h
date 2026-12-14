#pragma once
#include <QObject>
#include <QTranslator>

// Construct before the workspace so that new sample conversations use the UI language.
class Language final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString choice READ choice WRITE setChoice NOTIFY changed)
    Q_PROPERTY(QString locale READ locale NOTIFY changed)
public:
    explicit Language(bool persistent, const QString &overrideLanguage = {});
    ~Language() override;
    QString choice() const { return preference; }
    QString locale() const { return selected; }
    void setChoice(const QString &language);
    static bool supports(const QString &language);
signals:
    void changed();
private:
    void apply(const QString &language);
    void unload();
    bool persistent;
    QString preference;
    QString selected;
    QTranslator app;
    QTranslator qtBase;
    QTranslator qtQuick;
};
