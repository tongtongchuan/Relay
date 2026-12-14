#include "codeformat_p.h"
#include <QRegularExpression>
#include <QStringTokenizer>

#ifdef RELAY_HAS_KSYNTAX
#include <KSyntaxHighlighting/AbstractHighlighter>
#include <KSyntaxHighlighting/Definition>
#include <KSyntaxHighlighting/Format>
#include <KSyntaxHighlighting/Repository>
#include <KSyntaxHighlighting/State>
#endif

namespace {
constexpr auto keyword = "#8050b0";
constexpr auto comment = "#6b7380";
constexpr auto literal = "#147364";
constexpr auto number = "#ae590a";
constexpr auto function = "#285cb5";

QString span(QStringView text, const char *color = nullptr) {
    const auto escaped = text.toString().toHtmlEscaped();
    return color ? "<font color=\"" + QString::fromLatin1(color) + "\">" + escaped + "</font>" : escaped;
}

QString genericLine(QStringView line) {
    static const QRegularExpression token(
        R"re(//.*|#[^\d].*|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|\b(?:export|from|import|return|function|def|class|if|else|for|void|int|const|var|let|async|await|new|null|true|false)\b|\b\d+\b|\b\w+(?=\())re");
    auto it = token.globalMatchView(line);
    QString result;
    qsizetype from = 0;
    while (it.hasNext()) {
        const auto match = it.next();
        const auto word = match.capturedView();
        const auto ch = word.front();
        const char *color = keyword;
        if (ch == u'/' || ch == u'#')
            color = comment;
        else if (ch == u'"' || ch == u'\'')
            color = literal;
        else if (ch.isDigit())
            color = number;
        else if (match.capturedEnd() < line.size() && line[match.capturedEnd()] == u'(')
            color = function;
        result += span(line.sliced(from, match.capturedStart() - from)) + span(word, color);
        from = match.capturedEnd();
    }
    return result + span(line.sliced(from));
}

#ifdef RELAY_HAS_KSYNTAX
using namespace KSyntaxHighlighting;

const char *colorFor(Theme::TextStyle style) {
    switch (style) {
    case Theme::ControlFlow: case Theme::Keyword: case Theme::DataType:
    case Theme::Import: case Theme::Preprocessor: return keyword;
    case Theme::Comment: case Theme::Documentation: case Theme::Annotation: return comment;
    case Theme::Char: case Theme::SpecialChar: case Theme::String:
    case Theme::VerbatimString: case Theme::SpecialString: return literal;
    case Theme::DecVal: case Theme::BaseN: case Theme::Float: case Theme::Constant: return number;
    case Theme::Function: case Theme::BuiltIn: return function;
    default: return nullptr;
    }
}

// Keep the repository and the active filename lookup across individual diff
// rows. State, however, only belongs to the current Markdown code block.
class Highlighter final : public AbstractHighlighter {
public:
    bool select(const QString &hint) {
        if (hint != m_hint) {
            m_hint = hint;
            auto def = m_repository.definitionForName(hint);
            if (!def.isValid())
                def = m_repository.definitionForFileName(hint);
            if (!def.isValid() && !hint.contains('.'))
                def = m_repository.definitionForFileName("code." + hint);
            setDefinition(def);
        }
        return definition().isValid();
    }

    QString render(QStringView line, State &state) {
        m_line = line;
        m_output.clear();
        state = highlightLine(line, state);
        m_line = {};
        return m_output;
    }

private:
    void applyFormat(int offset, int length, const Format &format) override {
        m_output += span(m_line.sliced(offset, length), colorFor(format.textStyle()));
    }

    Repository m_repository;
    QString m_hint;
    QStringView m_line;
    QString m_output;
};
#endif
}

QString CodeFormat::html(const QString &code, const QString &languageOrPath) {
    // Minified files can otherwise generate megabytes of tags for one line.
    if (code.size() > 128 * 1024)
        return code.toHtmlEscaped();
#ifdef RELAY_HAS_KSYNTAX
    Highlighter *syntax = nullptr;
    if (!languageOrPath.isEmpty() && languageOrPath.size() <= 1024) {
        static thread_local Highlighter instance;
        if (instance.select(languageOrPath))
            syntax = &instance;
    }
    State state;
#else
    Q_UNUSED(languageOrPath);
#endif

    QString output;
    output.reserve(code.size());
    bool first = true;
    for (const auto line : QStringView(code).tokenize(u'\n')) {
        if (!first)
            output += u'\n';
        first = false;
        if (line.size() > 4096)
            output += span(line);
#ifdef RELAY_HAS_KSYNTAX
        else if (syntax)
            output += syntax->render(line, state);
#endif
        else
            output += genericLine(line);
        if (output.size() > code.size() + maxMarkup)
            return code.toHtmlEscaped();
    }
    return output;
}
