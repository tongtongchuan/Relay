#include "JsonLineProcess.h"

namespace relay {

JsonLineProcess::JsonLineProcess(QObject *parent)
    : QObject(parent), m_reader(this)
{
    connect(&m_reader, &JsonLineReader::lineReceived, this, &JsonLineProcess::lineReceived);
    connect(&m_reader, &JsonLineReader::lineRejected, this, &JsonLineProcess::lineRejected);
}

bool JsonLineProcess::start(const QString &program, const QStringList &arguments)
{
    if (m_process)
        return false;

    m_process = new QProcess(this);
    m_inputClosed = false;
    m_process->setProcessChannelMode(QProcess::SeparateChannels);
    connect(m_process, &QProcess::started, this, &JsonLineProcess::started);
    connect(m_process, &QProcess::readyReadStandardOutput, this, &JsonLineProcess::readOutput);
    connect(m_process, &QProcess::readyReadStandardError, this, &JsonLineProcess::readDiagnostics);
    connect(m_process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        // A crash also emits finished(). FailedToStart never does.
        if (error == QProcess::Crashed)
            return;
        if (error == QProcess::FailedToStart) {
            m_process->deleteLater();
            m_process = nullptr;
        } else if (error == QProcess::WriteError) {
            m_inputClosed = true;
        }
        emit processError(error);
    });
    connect(m_process, &QProcess::finished, this, [this](int code, QProcess::ExitStatus status) {
        readOutput();
        readDiagnostics();
        m_reader.finish();
        m_process->deleteLater();
        m_process = nullptr;
        emit finished(code, status);
    });
    m_process->start(program, arguments);
    return true;
}

bool JsonLineProcess::send(QByteArray bytes)
{
    if (!m_process || m_inputClosed || m_process->state() != QProcess::Running)
        return false;

    const auto available = MaxPendingWriteBytes - m_process->bytesToWrite();
    if (available <= 0)
        return false;
    // Include the newline in the limit. Never leave a partial record in the pipe.
    if (bytes.size() >= available || bytes.contains('\n'))
        return false;
    bytes.append('\n');
    return m_process->write(bytes) == bytes.size();
}

void JsonLineProcess::closeInput()
{
    if (m_process && !m_inputClosed) {
        m_inputClosed = true;
        m_process->closeWriteChannel();
    }
}

void JsonLineProcess::kill()
{
    if (m_process) {
        m_inputClosed = true;
        m_process->kill();
    }
}

void JsonLineProcess::readOutput()
{
    m_reader.append(m_process->readAllStandardOutput());
}

void JsonLineProcess::readDiagnostics()
{
    // Child diagnostics can include credentials, paths and message bodies.
    const auto count = m_process->readAllStandardError().size();
    if (count)
        emit standardErrorRead(count);
}

} // namespace relay
