#pragma once
#include <QString>

namespace CodeFormat {
// Limit additional HTML, even when every short token gets its own colour.
inline constexpr qsizetype maxMarkup = 32 * 1024;
// Escaped text and inline colour tags, without a surrounding block.
QString html(const QString &code, const QString &languageOrPath);
}
