#include <QCoreApplication>
#include <QFile>
#include <QLocalSocket>
#include <QProcess>
#include <cstdlib>
#include <iostream>

// The launcher, child and grandchild each own a separate local connection.
// In particular a launcher exiting cleanly must not clean up its own child:
// that would mask a leak in Relay. All workers time out if the test fails.
int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    const auto arguments = app.arguments();
    const auto server = arguments.value(1);
    const int depth = arguments.value(2).toInt();
    QProcess child;
    if (depth < 2) {
        child.setStandardInputFile(QProcess::nullDevice());
        child.setStandardOutputFile(QProcess::nullDevice());
        child.setStandardErrorFile(QProcess::nullDevice());
        child.start(app.applicationFilePath(), {server, QString::number(depth + 1)});
        if (!child.waitForStarted(5000))
            return 1;
    }

    QLocalSocket socket;
    socket.connectToServer(server);
    if (!socket.waitForConnected(5000) || socket.write(QByteArray::number(depth)) != 1)
        std::_Exit(2);
    if (socket.bytesToWrite() && !socket.waitForBytesWritten(5000))
        std::_Exit(3);

    if (depth == 0 && arguments.value(3) == "graceful") {
        std::string request;
        if (!std::getline(std::cin, request) || request != R"({"cancel":true})")
            std::_Exit(4);
        std::cout << R"({"cancelled":true})" << std::endl;
        if (std::getline(std::cin, request) || !std::cin.eof())
            std::_Exit(5);
        QFile marker("closed");
        if (!marker.open(QIODevice::WriteOnly))
            std::_Exit(6);
        marker.close();
    } else {
        socket.waitForReadyRead(15000);
    }
    std::_Exit(0);
}
