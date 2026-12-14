#include "profiles.h"
#include "agentregistry.h"
#include <QDir>

Profiles::Profiles(bool persistent) : persistent(persistent) {
    if (persistent) {
        programs["Codex"] = settings.value("codexPath").toString();
        programs["Pi"] = settings.value("piPath").toString();
        programs["ACP"] = settings.value("acpPath").toString();
        acpArguments = settings.value("acpArguments").toString();
    }
}

bool Profiles::supports(const QString &name) {
    return name == "Codex" || name == "Pi" || name == "ACP";
}

QString Profiles::program(const QString &name) const {
    return programs.value(name);
}

QString Profiles::arguments(const QString &name) const {
    return name == "ACP" ? acpArguments : QString();
}

QVariantMap Profiles::get(const QString &name) const {
    auto result = check(name, program(name), arguments(name));
    result["program"] = QDir::toNativeSeparators(program(name));
    result["arguments"] = arguments(name);
    return result;
}

QVariantMap Profiles::check(const QString &name, const QString &path, const QString &arguments) const {
    return AgentRegistry::describe(name, QDir::fromNativeSeparators(path.trimmed()), arguments.trimmed());
}

Agent *Profiles::create(const QString &name) const {
    return AgentRegistry::create(name, program(name), arguments(name));
}

void Profiles::save(const QString &name, const QString &path, const QString &arguments) {
    if (!supports(name))
        return;
    programs[name] = QDir::fromNativeSeparators(path.trimmed());
    if (name == "ACP")
        acpArguments = arguments.trimmed();
    if (persistent) {
        settings.setValue(name.toLower() + "Path", program(name));
        if (name == "ACP")
            settings.setValue("acpArguments", acpArguments);
    }
    emit changed();
}
