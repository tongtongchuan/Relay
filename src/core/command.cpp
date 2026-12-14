#include "command.h"
#include <QDir>
#include <QRegularExpression>
#include <QStandardPaths>

Command::Command(const QString &directory, QObject *parent) : QObject(parent), directory(directory) {
    process.setWorkingDirectory(directory);
    process.setProcessChannelMode(QProcess::MergedChannels);
    process.setStandardInputFile(QProcess::nullDevice());
    update.setInterval(50);
    update.setSingleShot(true);
    connect(&update, &QTimer::timeout, this, &Command::outputChanged);
    connect(&process, &QProcess::readyRead, this, &Command::drain);
    connect(&process, &QProcess::started, this, [this] {
        if (status == "stopping")
            process.killTree();
    });
    connect(&process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart)
            fail(tr("无法启动命令。%1").arg(process.errorString()));
    });
    connect(&process, &QProcess::finished, this, [this](int code, QProcess::ExitStatus exit) {
        drain();
        update.stop();
        result = code;
        status = status == "stopping" ? "stopped" : exit == QProcess::NormalExit ? "exited" : "failed";
        emit outputChanged();
        emit changed();
        emit finished();
    });
}

Command::~Command() {
    process.disconnect(this);
}

void Command::clear() {
    if (busy())
        return;
    line.clear();
    buffer.clear();
    status = "idle";
    emit outputChanged();
    emit changed();
}

void Command::fail(const QString &text) {
    buffer = text;
    status = "failed";
    emit outputChanged();
    emit changed();
    emit finished();
}

void Command::run(const QString &text) {
    if (busy() || text.trimmed().isEmpty())
        return;
    line = text.trimmed();
    if (directory.isEmpty() || !QDir(directory).exists())
        return fail(tr("请先打开本地项目。"));
    auto args = QProcess::splitCommand(line);
    if (args.isEmpty() || line.contains(QChar::Null) || line.contains('\n') || QString(line).remove("\"\"\"").count('"') % 2)
        return fail(tr("请检查命令中的双引号和换行。"));
    QString program = QDir::fromNativeSeparators(args.takeFirst());
    if (QDir::isRelativePath(program)) {
        program = program.contains('/') ? QDir(directory).absoluteFilePath(program)
                                        : QStandardPaths::findExecutable(program);
    }
    if (program.isEmpty())
        return fail(tr("找不到程序，请检查名称或输入完整路径。"));
    decoder.resetState();
    buffer.clear();
    result = 0;
    status = "running";
    emit outputChanged();
    emit changed();
    process.start(program, args, QIODevice::ReadOnly);
}

void Command::drain() {
    const auto data = process.readAll();
    if (data.isEmpty())
        return;
    static const QRegularExpression ansi(R"(\x1b\[[0-?]*[ -/]*[@-~])");
    const QString text = decoder(data);
    buffer += QString(text).remove(ansi);
    if (buffer.size() > 128 * 1024)
        buffer = buffer.right(128 * 1024);
    if (!update.isActive())
        update.start();
}

void Command::stop() {
    if (status != "running")
        return;
    status = "stopping";
    emit changed();
    if (process.state() == QProcess::Running)
        process.killTree();
}
