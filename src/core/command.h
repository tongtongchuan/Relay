#pragma once

#include "transport/taskprocess.h"
#include <QStringDecoder>
#include <QTimer>

// Non-interactive, user-initiated commands. Each workspace retains its own output.
class Command final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY changed)
    Q_PROPERTY(QString commandLine READ commandLine NOTIFY changed)
    Q_PROPERTY(QString output READ output NOTIFY outputChanged)
    Q_PROPERTY(QString state READ state NOTIFY changed)
    Q_PROPERTY(int exitCode READ exitCode NOTIFY changed)
public:
    explicit Command(const QString &directory, QObject *parent = nullptr);
    ~Command() override;
    bool busy() const { return status == "running" || status == "stopping"; }
    QString commandLine() const { return line; }
    QString output() const { return buffer; }
    QString state() const { return status; }
    int exitCode() const { return result; }
    Q_INVOKABLE void run(const QString &text);
    Q_INVOKABLE void stop();
    Q_INVOKABLE void clear();

signals:
    void changed();
    void outputChanged();
    void finished();

private:
    void drain();
    void fail(const QString &text);
    const QString directory;
    QString status = "idle";
    QString line;
    QString buffer;
    int result = 0;
    TaskProcess process;
    QTimer update;
    QStringDecoder decoder{QStringDecoder::Utf8};
};
