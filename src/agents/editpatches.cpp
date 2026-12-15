#include "editpatches.h"
#include "rendering/preview.h"

#include <QDir>
#include <QRegularExpression>
#include <QUrl>
#include <algorithm>
#include <utility>

namespace {
// Retain enough for the shared previewer to detect and label truncation.
constexpr auto perFile = PreviewLimits::maxBytes + 1;
constexpr qsizetype perTurn = 4 * 1024 * 1024;

QString relativePath(const QString &directory, const QString &file) {
    if (file.isEmpty() || file.contains(QChar::Null) || file.size() > 32768)
        return {};
    auto path = QDir::fromNativeSeparators(file);
    if (QDir::isAbsolutePath(path))
        path = QDir(directory).relativeFilePath(path);
    path = QDir::cleanPath(path);
    if (QDir::isAbsolutePath(path) || path == "." || path == ".." || path.startsWith("../"))
        return {};
    return path;
}

// Pi normalizes its tool argument before resolving it against the working
// directory. ACP supplies literal filenames and must bypass this expansion.
QString piPath(QString path) {
    static const QRegularExpression spaces(QStringLiteral("[\u00A0\u2000-\u200A\u202F\u205F\u3000]"));
    path.replace(spaces, " ");
    if (path.startsWith('@'))
        path.remove(0, 1);
#ifdef Q_OS_WIN
    static const QRegularExpression drive(R"(^/(?:mnt/|cygdrive/)?([a-z])(?:/|$))",
                                          QRegularExpression::CaseInsensitiveOption);
    const auto match = drive.match(path);
    if (match.hasMatch() && !path.contains('\\'))
        path = match.captured(1).toUpper() + ":/" + path.sliced(match.capturedEnd());
    path = QDir::fromNativeSeparators(path);
#endif
    if (path == "~" || path.startsWith("~/"))
        return QDir::homePath() + path.sliced(1);
    if (path.startsWith("file://")) {
        QUrl url(path, QUrl::StrictMode);
        if (url.host() == "localhost")
            url.setHost({});
        return url.toLocalFile();
    }
    return path;
}

QString headerPath(QString name) {
    if (!name.contains('\\') && !name.contains('"') && !name.contains('\t') &&
        !name.contains('\n') && !name.contains('\r'))
        return name;
    name.replace("\\", "\\\\").replace("\"", "\\\"").replace("\t", "\\t")
        .replace("\n", "\\n").replace("\r", "\\r");
    return '"' + name + '"';
}

QString headers(const QString &path, bool created, bool deleted) {
    const auto from = headerPath("a/" + path);
    const auto to = headerPath("b/" + path);
    // An explicit file delimiter also ends a hunk cut short by the preview budget.
    return "diff --git " + from + ' ' + to + "\n--- " + (created ? "/dev/null" : from) +
           "\n+++ " + (deleted ? "/dev/null" : to) + '\n';
}

QStringView firstLine(QStringView text) {
    const auto pos = text.indexOf(u'\n');
    return pos < 0 ? text : text.first(pos + 1);
}

QStringView lastLine(QStringView text) {
    const auto length = text.size() - text.endsWith(u'\n');
    return text.sliced(text.first(length).lastIndexOf(u'\n') + 1);
}

qsizetype countLines(QStringView text) {
    return text.count(u'\n') + (!text.isEmpty() && !text.endsWith(u'\n'));
}

// ACP supplies complete old and new text. Remove common outer lines before
// constructing a hunk, so even a change at the end of a large file is visible.
QString hunk(QStringView before, QStringView after) {
    qsizetype skipped = 0;
    while (!before.isEmpty() && !after.isEmpty()) {
        const auto line = firstLine(before);
        if (line != firstLine(after))
            break;
        before = before.sliced(line.size());
        after = after.sliced(line.size());
        ++skipped;
    }
    while (!before.isEmpty() && !after.isEmpty()) {
        const auto line = lastLine(before);
        if (line != lastLine(after))
            break;
        before.chop(line.size());
        after.chop(line.size());
    }
    const auto removed = countLines(before);
    const auto added = countLines(after);
    QString out = QString("@@ -%1,%2 +%3,%4 @@\n")
                      .arg(skipped + (removed != 0)).arg(removed)
                      .arg(skipped + (added != 0)).arg(added);
    int lines = 0;
    const auto append = [&](QChar sign, QStringView text) {
        while (!text.isEmpty() && out.size() < perFile && lines++ <= PreviewLimits::maxLines) {
            auto line = firstLine(text);
            out += sign;
            out += line.left(perFile - out.size());
            if (!line.endsWith(u'\n'))
                out += "\n\\ No newline at end of file\n";
            text = text.sliced(line.size());
        }
    };
    // Preserve matching lines between disjoint edits. Keep the alignment
    // table small, falling back to one replacement for a very large window.
    if (removed && added && removed + added <= PreviewLimits::maxLines &&
        removed * added <= 256 * 1024 && before.size() + after.size() <= perFile) {
        const auto split = [](QStringView text) {
            QList<QStringView> lines;
            while (!text.isEmpty()) {
                const auto line = firstLine(text);
                lines.append(line);
                text = text.sliced(line.size());
            }
            return lines;
        };
        const auto a = split(before), b = split(after);
        QList<int> table((removed + 1) * (added + 1), 0);
        const auto length = [&](qsizetype i, qsizetype j) -> int & { return table[i * (added + 1) + j]; };
        for (auto i = removed; i-- > 0;) {
            for (auto j = added; j-- > 0;)
                length(i, j) = a[i] == b[j] ? 1 + length(i + 1, j + 1)
                                            : std::max(length(i + 1, j), length(i, j + 1));
        }
        for (qsizetype i = 0, j = 0; i < removed || j < added;) {
            if (i < removed && j < added && a[i] == b[j]) {
                append(u' ', a[i++]);
                ++j;
            } else if (j == added || (i < removed && length(i + 1, j) >= length(i, j + 1))) {
                append(u'-', a[i++]);
            } else {
                append(u'+', b[j++]);
            }
        }
    } else {
        append(u'-', before);
        append(u'+', after);
    }
    return out;
}
}

void EditPatches::patch(const QString &directory, const QString &file, const QString &unified) {
    const auto start = unified.indexOf("--- ");
    if (start < 0)
        return;
    const auto end = unified.indexOf("\n+++ ", start);
    if (end < 0 || end - start > 32772)
        return;
    const auto body = unified.indexOf("\n@@ ", end);
    if (body < 0 || body - end > 32773)
        return;
    const auto from = unified.sliced(start + 4, end - start - 4).section('\t', 0, 0);
    const auto to = unified.sliced(end + 5, body - end - 5).section('\t', 0, 0);
    // Pi uses the literal tool path on both sides, even for paths beginning
    // with a/ or b/. Prefer the original argument over parsing those prefixes.
    const auto raw = file.isEmpty() ? (to == "/dev/null" ? from : to) : file;
    const auto path = relativePath(directory, piPath(raw));
    if (!path.isEmpty())
        add(path, headers(path, from == "/dev/null", to == "/dev/null"), QStringView(unified).sliced(body + 1));
}

void EditPatches::replace(const QString &directory, const QString &file, const QString &before,
                          const QString &after) {
    const auto path = relativePath(directory, file);
    if (path.isEmpty() || (before.isNull() && after.isNull()) ||
        (before.isNull() == after.isNull() && before == after))
        return;
    add(path, headers(path, before.isNull(), after.isNull()), hunk(before, after));
}

void EditPatches::add(const QString &path, const QString &header, QStringView hunks) {
    auto it = files.find(path);
    const bool fresh = it == files.end();
    const qsizetype previous = fresh ? 0 : it->size();
    if (previous >= perFile)
        return;
    QString entry = fresh ? header : QString();
    entry += hunks.left(std::max<qsizetype>(0, perFile - previous - entry.size()));
    if (!entry.endsWith('\n'))
        entry += '\n';
    if (size + entry.size() > perTurn || (fresh && files.size() >= PreviewLimits::maxFiles)) {
        omitted = true;
        return;
    }
    size += entry.size();
    if (fresh)
        files.insert(path, std::move(entry));
    else
        *it += entry;
    changed = true;
}

QString EditPatches::snapshot() {
    QString result;
    result.reserve(size);
    for (const auto &patch : std::as_const(files))
        result += patch;
    changed = false;
    return result;
}
