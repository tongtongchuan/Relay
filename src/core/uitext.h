#pragma once

#include <QCoreApplication>

// Keep source strings and arguments separate until display. External diagnostics
// have no source and must stay verbatim, even if they match a Relay string.
struct UiText {
    const char *context = nullptr;
    const char *source = nullptr;
    QString detail;

    bool isEmpty() const { return !source && detail.isEmpty(); }
    QString message() const {
        if (!source)
            return detail;
        const auto text = QCoreApplication::translate(context, source);
        return detail.isNull() ? text : text.arg(detail);
    }
};
