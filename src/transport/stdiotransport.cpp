#include "stdiotransport.h"

#include <QJsonDocument>
#include <QTimer>
#include <utility>

StdioTransport::StdioTransport() {
    // Stderr may contain credentials or prompts. Keep it out of the message stream.
    process.setStandardErrorFile(QProcess::nullDevice());
    connect(&process, &QProcess::started, this, [this] {
        if (state == Active)
            emit started();
    });
    connect(&process, &QProcess::readyReadStandardOutput, this, [this] { readLines(); });
    connect(&process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            // A failed launch does not send QProcess::finished.
            if (state == Closing)
                complete();
            else
                fail(Failure::Launch, process.errorString());
        } else if (error == QProcess::ReadError || error == QProcess::WriteError) {
            fail(Failure::Communication, process.errorString());
        }
    });
    connect(&process, &QProcess::finished, this, [this](int code) {
        if (state == Active) {
            // The last record may be unterminated. Its receiver can close normally.
            readLines(true);
            if (state == Active)
                fail(Failure::UnexpectedExit, QString::number(code));
        } else if (state == Closing) {
            complete();
        }
    });
}

StdioTransport::~StdioTransport() {
    // TaskProcess reaps the process group if its owner goes away mid-stream.
    process.disconnect(this);
}

void StdioTransport::start(const QString &program, const QStringList &arguments, const QString &directory) {
    if (state != Idle)
        return;
    state = Active;
    process.setWorkingDirectory(directory);
    process.start(program, arguments);
}

void StdioTransport::send(const QJsonObject &message) {
    if (state != Active)
        return;
    const auto bytes = QJsonDocument(message).toJson(QJsonDocument::Compact) + '\n';
    if (process.state() != QProcess::Running || process.write(bytes) != bytes.size())
        fail(Failure::Write);
}

void StdioTransport::readLines(bool last) {
    // Frame bytes before decoding UTF-8. Only scan newly arrived data for delimiters.
    constexpr qsizetype limit = 32 * 1024 * 1024;
    auto bytes = process.readAllStandardOutput();
    if (last)
        bytes += '\n';
    qsizetype start = 0;
    while (state == Active && start < bytes.size()) {
        const auto end = bytes.indexOf('\n', start);
        const auto length = (end < 0 ? bytes.size() : end) - start;
        if (length > limit - partial.size()) {
            fail(Failure::FrameTooLarge);
            return;
        }
        partial.append(bytes.constData() + start, length);
        if (end < 0)
            return;
        start = end + 1;
        const auto line = std::exchange(partial, {}).trimmed();
        if (line.isEmpty())
            continue;
        const auto doc = QJsonDocument::fromJson(line);
        if (!doc.isObject()) {
            fail(Failure::InvalidFrame);
            return;
        }
        emit received(doc.object());
    }
}

void StdioTransport::fail(Failure failure, const QString &detail) {
    if (state != Active)
        return;
    state = Closing;
    emit failed(failure, detail);
    shutdown();
}

void StdioTransport::close() {
    if (state == Closing || state == Closed)
        return;
    state = Closing;
    shutdown();
}

void StdioTransport::shutdown() {
    partial.clear();
    if (process.state() == QProcess::NotRunning) {
        complete();
        return;
    }
    process.closeWriteChannel();
    QTimer::singleShot(500, &process, &TaskProcess::killTree);
}

void StdioTransport::complete() {
    if (state != Closing)
        return;
    state = Closed;
    emit closed();
}
