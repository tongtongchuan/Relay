#include "agentprogram.h"

#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QStandardPaths>

namespace {
QString findProgram(QString name) {
#ifdef Q_OS_WIN
    // QProcess does not run cmd.exe wrappers. Prefer a native launcher if installed.
    name += ".exe";
#endif
    // Do not let an empty or relative PATH entry select a program from a project.
    QStringList paths;
    for (const auto &path : qEnvironmentVariable("PATH").split(QDir::listSeparator(), Qt::SkipEmptyParts)) {
        if (QDir::isAbsolutePath(path))
            paths << path;
    }
    return paths.isEmpty() ? QString() : QStandardPaths::findExecutable(name, paths);
}
}

AgentProgram AgentProgram::resolve(const QString &name, const QString &configured) {
    const auto command = name == "ACP" ? QStringLiteral("acp-agent") : name.toLower();
    const auto program = configured.isEmpty() ? findProgram(command) : configured;
    const QFileInfo file(program);
    const QString suffix = file.suffix().toLower();
    const bool script = suffix == "js" || suffix == "mjs" || suffix == "cjs";
    const QString interpreter = script ? findProgram("node") : QString();
    QString error;
    if (program.isEmpty()) {
        error = QCoreApplication::translate("AgentRegistry", "Could not find %1. Install the CLI or enter its full path in Settings.").arg(name);
    } else if (!file.isAbsolute() || program.contains(QChar::Null) || !file.isFile()
               || !(script ? file.isReadable() : file.isExecutable())) {
        error = QCoreApplication::translate("AgentRegistry", "Could not start %1. Enter the full path to the executable in Settings.").arg(name);
    } else if (script && interpreter.isEmpty()) {
        error = QCoreApplication::translate("AgentRegistry", "To run the %1 script, add Node.js to PATH.").arg(name);
#ifdef Q_OS_WIN
    } else if (!script && suffix != "exe") {
        error = QCoreApplication::translate("AgentRegistry", "Select the %1 .exe file or JavaScript entry point.").arg(name);
#endif
    }
    return {program, interpreter, error};
}
