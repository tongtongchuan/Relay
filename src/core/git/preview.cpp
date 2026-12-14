#include "project_p.h"
#include "rendering/diff/review.h"

#include <QCoreApplication>
#include <QFile>
#include <QRegularExpression>

namespace Git {
using Review::previewBytes;
using Review::limitLines;

QByteArray Project::readFile(const QString &path, qsizetype limit) const {
    // Prefix the directory explicitly. On Unix a literal name starting with
    // ':' is a valid Git path, but QDir::filePath treats it as a Qt resource.
    const QFileInfo info(dir.absolutePath() + '/' + path);
    if (!localPath(path) || !info.isFile() || info.isSymLink()
        || !localPath(dir.relativeFilePath(info.canonicalFilePath())))
        throw Failure{QCoreApplication::translate("Repository", "Only regular files within the project can be previewed.")};
    QFile file(info.filePath());
    if (!file.open(QIODevice::ReadOnly))
        throw Failure{file.errorString()};
    return file.read(limit);
}

static QString newFilePatch(const QString &path, const QByteArray &bytes, bool binary) {
    auto quoted = [&path](const QString &prefix) {
        QString name = prefix + path;
        if (name.contains(QRegularExpression(R"(["\\\n\t\r])"))) {
            name.replace("\\", "\\\\").replace("\"", "\\\"").replace("\t", "\\t");
            name.replace("\n", "\\n").replace("\r", "\\r");
            name = '"' + name + '"';
        }
        return name;
    };
    const auto destination = quoted("b/");
    QString patch = "diff --git " + quoted("a/") + " " + destination + "\nnew file mode 100644\n";
    if (binary)
        return patch + "Binary files /dev/null and " + destination + " differ\n";
    if (bytes.isEmpty())
        return patch;
    auto lines = QString::fromUtf8(bytes).split('\n');
    if (bytes.endsWith('\n'))
        lines.removeLast();
    patch += "--- /dev/null\n+++ " + destination + "\n@@ -0,0 +1," + QString::number(lines.size()) + " @@\n";
    patch += "+" + lines.join("\n+") + "\n";
    if (!bytes.endsWith('\n'))
        patch += "\\ No newline at end of file\n";
    return patch;
}

QVariantMap Project::inspect(const Request &request, const QVariantMap &change) const {
    const auto &path = request.path;
    const auto &mode = request.mode;
    const bool commit = mode == "commit";
    static const QRegularExpression hash("^(?:[a-f0-9]{40}|[a-f0-9]{64})$");
    if (commit ? !hash.match(path).hasMatch() : !localPath(path))
        throw Failure{QCoreApplication::translate("Repository", "Cannot preview this path or commit.")};

    QString text;
    bool binary = false;
    bool truncated = false;
    const bool newFile = change.value("worktreeStatus") == "?" && (mode == "diff" || mode == "unstaged");
    if (mode == "file" || newFile) {
        auto bytes = readFile(path, previewBytes + 1);
        truncated = bytes.size() > previewBytes;
        bytes.truncate(previewBytes);
        binary = bytes.contains('\0');
        limitLines(bytes, truncated);
        if (newFile)
            text = newFilePatch(path, bytes, binary);
        else if (!binary)
            text = QString::fromUtf8(bytes);
    } else {
        QStringList args;
        if (commit) {
            args = QStringList{"show", "--pretty=format:", "--no-show-signature", "--diff-merges=first-parent"}
                 + diffFlags + QStringList{path, "--", "."};
        } else {
            args = QStringList{"diff"} + diffFlags;
            if (mode == "staged")
                args << "--cached";
            else if (mode == "diff")
                args << (git({"rev-parse", "--verify", "--quiet", "HEAD"}, {.allowFailure = true}).code
                             ? emptyTree() : "HEAD");
            else if (mode != "unstaged")
                throw Failure{QCoreApplication::translate("Repository", "Unsupported preview mode.")};
            args << "--" << path;
            const auto oldPath = change.value("oldPath").toString();
            if (!oldPath.isEmpty())
                args << oldPath;
        }
        auto output = git(args, {.preview = true});
        truncated = output.truncated;
        limitLines(output.bytes, truncated);
        text = QString::fromUtf8(output.bytes);
        binary = output.bytes.contains("\nBinary files ");
    }
    const auto files = mode == "file" ? QVariantList{} : Review::files(text);
    const auto lines = files.isEmpty() ? QVariantList{} : files.front().toMap().value("lines").toList();
    return {{"text", text}, {"truncated", truncated}, {"binary", binary}, {"files", files}, {"lines", lines}};
}

} // namespace Git
