#pragma once

#include <QObject>
#include <QVariantMap>

struct Turn {
    QString directory;
    QString thread;
    QString prompt;
    QString model = {};
    bool writable = false;
    QString effort = {};
};

// An adapter owns a single turn. Its lifetime is independent of the selected session.
class Agent : public QObject {
    Q_OBJECT
public:
    using QObject::QObject;
    virtual void start(const Turn &turn) = 0;
    virtual void interrupt() = 0;
    virtual void decide(bool accept) = 0;
    virtual void retranslate() {}

signals:
    void threadReady(const QString &thread);
    void assistant(const QString &id, const QString &text, bool complete);
    void activity(const QString &id, const QString &kind, const QString &label,
                  const QString &details, const QString &state);
    void diff(const QString &patch);
    void approval(const QVariantMap &request);
    void finished(const QString &error, bool interrupted);
};
