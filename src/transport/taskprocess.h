#pragma once

#include <QProcess>
#include <memory>

// Each launch owns one process group. Closing a CLI's stdin and waiting for
// its reply remain protocol decisions. Forced stops include its helpers.
class TaskProcess final : public QProcess {
public:
    TaskProcess();
    ~TaskProcess() override;
    void start(const QString &program, const QStringList &args, OpenMode mode = ReadWrite);
    void killTree();

private:
#ifdef Q_OS_WIN
    struct Job;
    std::unique_ptr<Job> job;
#elif defined(Q_OS_UNIX)
    qint64 group = 0;
#endif
};
