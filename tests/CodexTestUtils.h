#pragma once

#include <QJsonObject>
#include <QSignalSpy>

namespace relay::test {

inline void clearPeerEnvironment()
{
    qunsetenv("RELAY_TEST_SCENARIO");
    qunsetenv("RELAY_TEST_READ_LOG");
    qunsetenv("RELAY_TEST_PEER_LOCK");
    qunsetenv("RELAY_TEST_HOME");
    qunsetenv("RELAY_TEST_UNSUBSCRIBE_RESULT");
}

inline QJsonValue outboundId(const QSignalSpy &messages, qsizetype index = 0)
{
    return messages.at(index).first().toJsonObject().value("id");
}

} // namespace relay::test
