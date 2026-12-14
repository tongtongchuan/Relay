#pragma once
#include "agents/agent.h"
#include <QSettings>

class Profiles final : public QObject {
    Q_OBJECT
public:
    explicit Profiles(bool persistent);
    static bool supports(const QString &name);
    Agent *create(const QString &name) const;
    Q_INVOKABLE QVariantMap get(const QString &name) const;
    Q_INVOKABLE QVariantMap check(const QString &name, const QString &program, const QString &arguments) const;
    Q_INVOKABLE void save(const QString &name, const QString &program, const QString &arguments = {});
signals:
    void changed();
private:
    QString program(const QString &name) const;
    QString arguments(const QString &name) const;
    bool persistent;
    QSettings settings;
    QHash<QString, QString> programs;
    QString acpArguments;
};
