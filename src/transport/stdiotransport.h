#pragma once

#include "taskprocess.h"
#include <QJsonObject>

// A single JSONL subprocess. A failure precedes closed(), which is emitted
// exactly once after the subprocess exits, including on a failed launch.
class StdioTransport final : public QObject {
    Q_OBJECT
public:
    enum class Failure { Launch, Communication, Write, FrameTooLarge, InvalidFrame, UnexpectedExit };
    Q_ENUM(Failure)

    StdioTransport();
    ~StdioTransport() override;
    void start(const QString &program, const QStringList &arguments, const QString &directory);
    void send(const QJsonObject &message);
    void close();

signals:
    void started();
    void received(const QJsonObject &message);
    void failed(Failure failure, const QString &detail);
    void closed();

private:
    void readLines(bool last = false);
    void fail(Failure failure, const QString &detail = {});
    void shutdown();
    void complete();

    enum State { Idle, Active, Closing, Closed };
    State state = Idle;
    TaskProcess process;
    QByteArray partial;
};
