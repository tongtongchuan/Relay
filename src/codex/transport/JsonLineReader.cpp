#include "JsonLineReader.h"

#include <utility>

namespace relay {

void JsonLineReader::append(QByteArrayView bytes)
{
    while (!bytes.isEmpty()) {
        const auto newline = bytes.indexOf('\n');
        const auto length = newline < 0 ? bytes.size() : newline;

        if (!m_discarding) {
            if (length > MaxLineBytes - m_line.size()) {
                // Ignore the entire oversized record, even if its suffix looks like JSON.
                m_line.clear();
                m_discarding = true;
                emit lineRejected(Error::LineTooLong);
            } else {
                m_line.append(bytes.data(), length);
            }
        }

        if (newline < 0)
            return;
        bytes = bytes.sliced(newline + 1);
        if (m_discarding) {
            m_discarding = false;
            continue;
        }

        emit lineReceived(std::exchange(m_line, {}));
    }
}

void JsonLineReader::finish()
{
    m_discarding = false;
    if (!m_line.isEmpty()) {
        m_line.clear();
        emit lineRejected(Error::TruncatedLine);
    }
}

} // namespace relay
