#pragma once

#include "JsonLineReader.h"

#include <QProcess>

namespace relay {

class JsonLineProcess final : public QObject
{
    Q_OBJECT

public:
    explicit JsonLineProcess(QObject *parent = nullptr);

    static constexpr qint64 MaxPendingWriteBytes = 1024 * 1024;

    bool isActive() const { return m_process != nullptr; }

    // A request is accepted only while idle. Launch success is reported by started().
    [[nodiscard]] bool start(const QString &program, const QStringList &arguments = {});
    // Queue a complete line only when it fits. Success does not imply delivery.
    [[nodiscard]] bool send(QByteArray bytes);
    void closeInput();
    void kill();

signals:
    void started();
    void lineReceived(const QByteArray &line);
    void lineRejected(JsonLineReader::Error reason);
    void standardErrorRead(qint64 byteCount);
    // FailedToStart ends a launch attempt. A started process always ends with finished().
    void processError(QProcess::ProcessError error);
    void finished(int exitCode, QProcess::ExitStatus status);

private:
    void readOutput();
    void readDiagnostics();

    JsonLineReader m_reader;
    QProcess *m_process = nullptr;
    bool m_inputClosed = false;
};

} // namespace relay
