#pragma once

#include <QByteArrayView>
#include <QString>

namespace relay::test {

inline QString correctionText(QByteArrayView scenario)
{
    return QString(scenario == "turn-swap-text" ? 500000 : 2049, 'x');
}

} // namespace relay::test
