#pragma once

#include <QLocalServer>
#include <QLockFile>

// Own the disk workspace for the lifetime of its Store. Other launches can
// request activation and a folder, but never run a second recovery/migration.
class Instance final : public QObject {
    Q_OBJECT
public:
    enum class Start { Primary, Forwarded, Unavailable };
    explicit Instance(const QString &database);
    Start start(const QString &folder);

signals:
    void activate(const QString &folder);

private:
    void accept();
    QLockFile lock;
    QLocalServer server;
    QString endpoint;
};
