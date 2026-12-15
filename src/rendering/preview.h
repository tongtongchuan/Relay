#pragma once

#include <QByteArray>

namespace PreviewLimits {
inline constexpr qsizetype maxFiles = 30000;
inline constexpr qsizetype maxBytes = 512 * 1024;
inline constexpr int maxLines = 6000;

inline void limitLines(QByteArray &bytes, bool &truncated) {
    qsizetype i = -1;
    for (int line = 0; line < maxLines; ++line) {
        i = bytes.indexOf('\n', i + 1);
        if (i < 0)
            return;
    }
    if (i + 1 < bytes.size()) {
        truncated = true;
        bytes.truncate(i + 1);
    }
}
} // namespace PreviewLimits
