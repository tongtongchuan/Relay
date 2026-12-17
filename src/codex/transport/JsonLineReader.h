#pragma once

#include <QByteArray>
#include <QByteArrayView>
#include <QObject>

namespace relay {

class JsonLineReader final : public QObject
{
    Q_OBJECT

public:
    using QObject::QObject;
    enum class Error { LineTooLong, TruncatedLine };
    Q_ENUM(Error)

    static constexpr qsizetype MaxLineBytes = 16 * 1024 * 1024;

    void append(QByteArrayView bytes);
    void finish();

signals:
    void lineReceived(const QByteArray &line);
    void lineRejected(Error reason);

private:
    QByteArray m_line;
    bool m_discarding = false;
};

} // namespace relay
