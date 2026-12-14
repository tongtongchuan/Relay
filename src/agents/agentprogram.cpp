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
        error = QCoreApplication::translate("AgentRegistry", "找不到 %1。请安装对应的 CLI，或在设置中指定完整路径。").arg(name);
    } else if (!file.isAbsolute() || program.contains(QChar::Null) || !file.isFile()
               || !(script ? file.isReadable() : file.isExecutable())) {
        error = QCoreApplication::translate("AgentRegistry", "无法启动 %1。请在设置中指定可执行文件的完整路径。").arg(name);
    } else if (script && interpreter.isEmpty()) {
        error = QCoreApplication::translate("AgentRegistry", "运行 %1 的脚本需要 PATH 中的 Node.js。").arg(name);
#ifdef Q_OS_WIN
    } else if (!script && suffix != "exe") {
        error = QCoreApplication::translate("AgentRegistry", "请指定 %1 的 .exe 文件或 JavaScript 入口脚本。").arg(name);
#endif
    }
    return {program, interpreter, error};
}
