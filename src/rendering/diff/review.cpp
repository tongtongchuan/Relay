#include "review.h"
#include "rendering/highlight/codeformat_p.h"
#include <QRegularExpression>

namespace {
// Git quotes a path as bytes, not Unicode code points. Decode the octal
// escapes before interpreting the complete string as UTF-8.
QString gitPath(QStringView path) {
    if (path.size() < 2 || !path.startsWith(u'"') || !path.endsWith(u'"'))
        return path.toString();

    const QByteArray quoted = path.sliced(1, path.size() - 2).toUtf8();
    QByteArray bytes;
    bytes.reserve(quoted.size());
    for (qsizetype i = 0; i < quoted.size(); ++i) {
        if (quoted[i] != '\\' || i + 1 == quoted.size()) {
            bytes += quoted[i];
            continue;
        }
        char c = quoted[++i];
        if (c >= '0' && c <= '3' && i + 2 < quoted.size()
            && quoted[i + 1] >= '0' && quoted[i + 1] <= '7'
            && quoted[i + 2] >= '0' && quoted[i + 2] <= '7') {
            bytes += char((c - '0') * 64 + (quoted[i + 1] - '0') * 8 + quoted[i + 2] - '0');
            i += 2;
        } else {
            static const QByteArray keys("abtnvfr");
            static const QByteArray values("\a\b\t\n\v\f\r");
            const auto pos = keys.indexOf(c);
            bytes += pos < 0 ? c : values[pos];
        }
    }
    return QString::fromUtf8(bytes);
}

QString headerPath(QStringView text) {
    const auto tab = text.indexOf(u'\t');
    QString path = gitPath(tab < 0 ? text : text.first(tab));
    if (path.startsWith("a/") || path.startsWith("b/"))
        path.remove(0, 2);
    return path;
}

struct File {
    QString oldPath, path, status = "modified";
    bool binary = false;
    bool hasHeaders = false;
    int added = 0, removed = 0;
    QVariantList rows;

    void gitHeader(QStringView names) {
        // Git leaves spaces unquoted. Even the substring " b/" can occur
        // in a path. Equal paths split exactly in the middle of the header.
        auto split = names.size() / 2;
        if (names.size() % 2 == 0 || names[split] != u' ') {
            split = names.indexOf(u" \"b/");
            if (split < 0)
                split = names.indexOf(u" b/");
            if (split < 0)
                split = names.indexOf(u' ');
        }
        oldPath = headerPath(split < 0 ? names : names.first(split));
        path = split < 0 ? oldPath : headerPath(names.sliced(split + 1));
    }

    void metadata(QStringView line) {
        if (line.startsWith(u"--- ")) {
            hasHeaders = true;
            oldPath = headerPath(line.sliced(4));
            if (oldPath == "/dev/null") {
                status = "added";
                oldPath.clear();
            }
        } else if (line.startsWith(u"+++ ")) {
            path = headerPath(line.sliced(4));
            if (path == "/dev/null") {
                status = "deleted";
                path = oldPath;
            }
        } else if (line.startsWith(u"new file mode ")) {
            status = "added";
            oldPath.clear();
        } else if (line.startsWith(u"deleted file mode ")) {
            status = "deleted";
        } else if (line.startsWith(u"rename from ") || line.startsWith(u"copy from ")) {
            status = line.startsWith(u"rename") ? "renamed" : "copied";
            oldPath = gitPath(line.sliced(status == "renamed" ? 12 : 10));
        } else if (line.startsWith(u"rename to ") || line.startsWith(u"copy to ")) {
            path = gitPath(line.sliced(line.startsWith(u"rename") ? 10 : 8));
        } else if (line.startsWith(u"Binary files ") || line == u"GIT binary patch") {
            binary = true;
        }
    }

    QVariantMap result(const QString &patch) const {
        return {{"path", path}, {"name", path.section('/', -1)}, {"oldPath", oldPath},
                {"status", status}, {"binary", binary}, {"added", added}, {"removed", removed},
                {"lines", rows}, {"patch", patch}};
    }
};

struct Hunk {
    qint64 before = 0, after = 0, remaining = 0;

    bool start(QStringView line) {
        static const QRegularExpression header(R"(^@@ -(\d{1,10})(?:,(\d{1,10}))? \+(\d{1,10})(?:,(\d{1,10}))? @@)");
        const auto match = header.matchView(line);
        if (!match.hasMatch())
            return false;

        before = match.capturedView(1).toLongLong();
        after = match.capturedView(3).toLongLong();
        // Context consumes a row on both sides. Stop at the declared count
        // so the next plain unified diff can begin without a diff --git line.
        auto count = [&](int i) { return match.hasCaptured(i) ? match.capturedView(i).toLongLong() : 1; };
        remaining = count(2) + count(4);
        return true;
    }

    void append(File &file, QStringView line, bool withRows) {
        const auto sign = line.front();
        if (sign != u'+' && sign != u'-' && sign != u' ')
            return; // Includes Git's "\ No newline at end of file".
        file.added += sign == u'+';
        file.removed += sign == u'-';
        remaining -= sign == u' ' ? 2 : 1;
        if (!withRows)
            return;
        file.rows << QVariantMap{{"sign", QString(sign)}, {"text", line.sliced(1).toString()},
                                 {"old", sign == u'+' ? QString() : QString::number(before++)},
                                 {"number", sign == u'-' ? QString() : QString::number(after++)}};
    }
};

template<class Visitor>
void parse(const QString &diff, bool withRows, Visitor visit) {
    File file;
    Hunk hunk;
    qsizetype start = 0;
    auto finish = [&](qsizetype end) {
        if (!file.path.isEmpty())
            visit(file, start, end - start);
        file = {};
        hunk = {};
        start = end;
    };

    for (qsizetype pos = 0; pos < diff.size();) {
        const auto newline = diff.indexOf(u'\n', pos);
        const auto end = newline < 0 ? diff.size() : newline;
        auto line = QStringView(diff).sliced(pos, end - pos);
        if (line.endsWith(u'\r'))
            line.chop(1);
        if (line.startsWith(u"diff --git ")) {
            finish(pos);
            file.gitHeader(line.sliced(11));
        } else if (!file.binary && !line.isEmpty()) {
            if (line.startsWith(u"@@ ") && hunk.start(line)) {
                if (withRows)
                    file.rows << QVariantMap{{"sign", "@"}, {"text", line.toString()}};
            } else if (hunk.remaining > 0) {
                hunk.append(file, line, withRows);
            } else {
                if (file.hasHeaders && line.startsWith(u"--- "))
                    finish(pos);
                file.metadata(line);
            }
        }
        pos = end + 1;
    }
    finish(diff.size());
}
}

void Review::limitLines(QByteArray &bytes, bool &truncated) {
    qsizetype i = -1;
    for (int line = 0; line < previewLines; ++line) {
        i = bytes.indexOf('\n', i + 1);
        if (i < 0)
            return;
    }
    if (i + 1 < bytes.size()) {
        truncated = true;
        bytes.truncate(i + 1);
    }
}

QVariantList Review::files(const QString &diff) {
    QVariantList result;
    parse(diff, true, [&](const File &file, qsizetype start, qsizetype length) {
        result << file.result(diff.sliced(start, length));
    });
    return result;
}

Review::Patch::Patch(const QString &diff) : text(diff) {
    parse(diff, false, [&](const File &file, qsizetype start, qsizetype length) {
        if (summary.size() >= maxFiles) {
            capped = true;
            return;
        }
        ranges.insert(file.path, {start, length});
        auto row = file.result({});
        row.remove("patch");
        row.remove("lines");
        summary.append(row);
    });
}

QVariantMap Review::Patch::inspect(const QString &path) const {
    if (!ranges.contains(path))
        return {};
    const auto [start, length] = ranges.value(path);
    auto bytes = QStringView(text).sliced(start, std::min(length, previewBytes)).toUtf8();
    bool truncated = length > previewBytes || bytes.size() > previewBytes;
    bytes.truncate(previewBytes);
    limitLines(bytes, truncated);
    const auto raw = QString::fromUtf8(bytes);
    const auto file = files(raw).value(0).toMap();
    return {{"path", path}, {"mode", "diff"}, {"text", raw}, {"truncated", truncated},
            {"lines", file.value("lines")}, {"binary", file.value("binary")}};
}

QString Review::highlight(const QString &line, const QString &path) {
    return "<pre style=\"font-family:'JetBrains Mono';margin:0;\">"
        + CodeFormat::html(line, path) + "</pre>";
}
