#pragma once

#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>

#include <iostream>

namespace peer {

inline QJsonObject load(const QString &name)
{
    QFile file(":/protocol/" + name + ".json");
    if (!file.open(QIODevice::ReadOnly))
        qFatal("Missing peer fixture");
    return QJsonDocument::fromJson(file.readAll()).object();
}

inline QJsonValue substitute(QJsonValue value, const QJsonObject &variables)
{
    if (value.isString() && value.toString().startsWith('$')) {
        const auto replacement = variables.value(value.toString().sliced(1));
        if (replacement.isUndefined())
            qFatal("Missing fixture variable");
        return replacement;
    }
    if (value.isObject()) {
        auto object = value.toObject();
        for (auto it = object.begin(); it != object.end(); ++it)
            it.value() = substitute(it.value(), variables);
        return object;
    }
    if (value.isArray()) {
        auto array = value.toArray();
        for (auto it = array.begin(); it != array.end(); ++it)
            *it = substitute(*it, variables);
        return array;
    }
    return value;
}

inline QJsonValue sample(const QString &key, const QJsonObject &variables = {})
{
    static const auto data = load("sample");
    if (!data.contains(key))
        qFatal("Unknown peer fixture");
    return substitute(data.value(key), variables);
}

// Record only the synthetic protocol test, after expansion, on the stdio side.
inline void trace(const QByteArray &direction, const QByteArray &line)
{
    static const bool enabled = qgetenv("RELAY_TEST_SCENARIO") == "turn-replay"
        && qEnvironmentVariableIsSet("RELAY_TEST_CAPTURE");
    if (!enabled)
        return;
    static QFile log(qEnvironmentVariable("RELAY_TEST_CAPTURE"));
    if (!log.isOpen() && !log.open(QIODevice::WriteOnly | QIODevice::NewOnly | QIODevice::Unbuffered))
        qFatal("Cannot record test exchange");
    const auto record = "[\"" + direction + "\"," + line + "]\n";
    if (log.write(record) != record.size())
        qFatal("Short write in test exchange");
}

inline QJsonObject receive()
{
    std::string line;
    if (!std::getline(std::cin, line))
        return {};
    const auto bytes = QByteArray::fromStdString(line);
    trace("Client", bytes);
    return QJsonDocument::fromJson(bytes).object();
}

inline void send(const QJsonObject &message)
{
    const auto bytes = QJsonDocument(message).toJson(QJsonDocument::Compact);
    trace("Server", bytes);
    std::cout << bytes.toStdString() << std::endl;
}

// Replay one sequence from the fixture. Both directions can be active at
// the same time, even with the same numeric request ID.
inline bool replay(const QString &sequence, QJsonObject variables, bool future)
{
    variables["user"] = sample("user", variables);
    if (sequence == "synthetic") {
        auto items = sample("mixed", variables).toArray();
        if (future)
            items.insert(3, load("compatibility").value("unknown"));
        variables["items"] = items;
        variables["view"] = "full";
    } else {
        variables["items"] = QJsonArray{variables.value("agent")};
        variables["chunk"] = variables.value("answer");
    }
    for (const auto &step : sample(sequence).toArray()) {
        const auto name = step.toString();
        const auto frame = sample(name, variables).toObject();
        if (name == "denial") {
            if (receive() != frame)
                return false;
        } else {
            send(frame);
        }
    }
    return true;
}

} // namespace peer
