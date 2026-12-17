#pragma once

#include <QQuickTextDocument>
#include <QtQml/qqmlregistration.h>

namespace relay {

class DraftText final : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON

public:
    Q_INVOKABLE QString read(QQuickTextDocument *editor) const
    {
        if (!editor || !editor->textDocument())
            return {};
        // TextArea.text also normalizes non-breaking spaces. Only convert the
        // document's paragraph and line breaks when submitting plain text.
        auto text = editor->textDocument()->toRawText();
        text.replace(QChar::ParagraphSeparator, u'\n');
        text.replace(QChar::LineSeparator, u'\n');
        return text;
    }
};

} // namespace relay
