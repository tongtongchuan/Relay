#include "instance.h"
#include <QCryptographicHash>
#include <QDir>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalSocket>
#include <QTimer>

Instance::Instance(const QString &database) : lock(database + ".lock") {
    lock.setStaleLockTime(0);
    // Short names fit Unix socket path limits, even with deep data directories.
    const auto id = QCryptographicHash::hash(database.toUtf8(), QCryptographicHash::Sha256);
    endpoint = "relay-" + QString::fromLatin1(id.toHex().first(32));
    server.setSocketOptions(QLocalServer::UserAccessOption);
    connect(&server, &QLocalServer::newConnection, this, &Instance::accept);
}

Instance::Start Instance::start(const QString &folder) {
    if (lock.tryLock(150)) {
        // Only the lock owner can discard a socket left by a crashed instance.
        if (!server.listen(endpoint)) {
            if (server.serverError() == QAbstractSocket::AddressInUseError)
                QLocalServer::removeServer(endpoint);
            if (!server.listen(endpoint))
                qWarning() << server.errorString();
        }
        return Start::Primary;
    }
    if (lock.error() != QLockFile::LockFailedError)
        return Start::Unavailable;
    QLocalSocket channel;
    channel.connectToServer(endpoint);
    if (!channel.waitForConnected(1500))
        return Start::Unavailable;
    const auto message = QJsonDocument(QJsonObject{{"folder", folder}}).toJson(QJsonDocument::Compact) + '\n';
    if (channel.write(message) != message.size() || !channel.waitForReadyRead(4000))
        return Start::Unavailable;
    return channel.read(1) == "1" ? Start::Forwarded : Start::Unavailable;
}

void Instance::accept() {
    while (auto *channel = server.nextPendingConnection()) {
        constexpr int limit = 128 * 1024;
        channel->setReadBufferSize(limit);
        connect(channel, &QLocalSocket::disconnected, channel, &QObject::deleteLater);
        QTimer::singleShot(5000, channel, &QLocalSocket::abort);
        auto receive = [this, channel] {
            if (!channel->canReadLine()) {
                if (channel->bytesAvailable() >= limit)
                    channel->abort();
                return;
            }
            const auto value = QJsonDocument::fromJson(channel->readLine()).object().value("folder");
            const auto folder = value.toString();
            if (!value.isString() || (!folder.isEmpty() && !QDir::isAbsolutePath(folder))) {
                channel->abort();
                return;
            }
            channel->write("1");
            channel->disconnectFromServer();
            emit activate(folder);
        };
        connect(channel, &QLocalSocket::readyRead, this, receive);
        receive();
    }
}
