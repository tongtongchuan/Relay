#include "agentregistry.h"
#include "agents/agentprogram.h"
#include "agents/acp/acp.h"
#include "agents/codex/codex.h"
#include "agents/pi/pi.h"

#include <QCoreApplication>
#include <QProcess>
#include <utility>

namespace {
bool validArguments(QString arguments) {
    // QProcess::splitCommand treats three consecutive double quotes as a literal quote.
    return !arguments.contains(QChar::Null) && arguments.remove("\"\"\"").count('"') % 2 == 0;
}

class Unavailable final : public Agent {
public:
    Unavailable(QString reason, QObject *parent) : Agent(parent), reason(std::move(reason)) {}
    void start(const Turn &) override {
        if (!reason.isEmpty())
            emit finished(std::exchange(reason, {}), false);
    }
    void interrupt() override {}
    void decide(bool) override {}

private:
    QString reason;
};
}

QVariantMap AgentRegistry::describe(const QString &name, const QString &executable, const QString &arguments) {
    const bool known = name == "Codex" || name == "Pi" || name == "ACP";
    const bool acp = name == "ACP";
    const auto program = known ? AgentProgram::resolve(name, executable) : AgentProgram{executable, {}, {}};
    QString error = program.error;
    if (!known) {
        error = QCoreApplication::translate("AgentRegistry", "Unknown agent %1.").arg(name);
    } else if (error.isEmpty() && !arguments.isEmpty() && !acp) {
        error = QCoreApplication::translate("AgentRegistry", "Only ACP supports custom launch arguments.");
    } else if (error.isEmpty() && !validArguments(arguments)) {
        error = QCoreApplication::translate("AgentRegistry", "Check for unmatched double quotes or invalid characters in the ACP arguments.");
    }
    return {{"name", name}, {"executable", program.executable}, {"interpreter", program.interpreter},
            {"available", error.isEmpty()}, {"error", error},
            {"supportsReadOnly", known && !acp}, {"supportsModel", known}, {"supportsEffort", known && !acp}};
}

Agent *AgentRegistry::create(const QString &name, const QString &executable, const QString &arguments, QObject *parent) {
    if (name == "Codex" && arguments.isEmpty())
        return new Codex(executable, parent);
    if (name == "Pi" && arguments.isEmpty())
        return new Pi(executable, parent);
    if (name == "ACP" && validArguments(arguments))
        return new Acp(executable, QProcess::splitCommand(arguments), parent);
    return new Unavailable(describe(name, executable, arguments)["error"].toString(), parent);
}
