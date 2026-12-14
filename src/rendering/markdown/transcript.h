#pragma once
#include <QString>

namespace Transcript {
// Rich text for Qt Quick. Only HTTP(S) anchors survive, no embedded resources.
QString markdown(const QString &text);
}
