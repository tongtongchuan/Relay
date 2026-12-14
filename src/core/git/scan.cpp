#include "project_p.h"
#include "rendering/diff/review.h"

#include <QCoreApplication>
#include <QStringDecoder>
#include <algorithm>

namespace Git {
using Review::previewBytes;
using Review::maxFiles;

QVariantMap Snapshot::change(const QString &path) const {
    for (const auto &entry : changes) {
        const auto file = entry.toMap();
        if (file.value("path") == path)
            return file;
    }
    return {};
}

// A path is not a text document. Removing an initial U+FEFF would collapse two
// distinct names onto the same staging action.
static QString gitName(QByteArrayView bytes) {
    QStringDecoder utf8(QStringDecoder::Utf8, QStringDecoder::Flag::ConvertInitialBom);
    return utf8(bytes);
}

void Project::listFiles(Snapshot &view) const {
    if (!view.root.isEmpty()) {
        const auto paths = read({"ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "."});
        for (const auto &raw : paths.split('\0')) {
            if (canceled->load())
                throw Failure{};
            if (raw.isEmpty() || !raw.isValidUtf8())
                continue;
            const auto path = gitName(raw);
            if (localPath(path) && QFileInfo(dir.absolutePath() + '/' + path).isFile())
                view.files.append(path);
            if (view.files.size() >= maxFiles)
                break;
        }
        view.files.removeDuplicates();
    } else {
        // Ordinary folders are usable even without Git. Never follow directory links.
        QStringList pending{dir.absolutePath()};
        while (!pending.isEmpty() && view.files.size() < maxFiles && !canceled->load()) {
            const QDir folder(pending.takeLast());
            for (const auto &entry : folder.entryInfoList(QDir::Files | QDir::Dirs | QDir::Hidden |
                                                           QDir::NoDotAndDotDot | QDir::NoSymLinks, QDir::NoSort)) {
                if (entry.fileName().compare(".git", Qt::CaseInsensitive) == 0)
                    continue;
                if (entry.isDir())
                    pending.append(entry.filePath());
                else if (entry.isFile())
                    view.files.append(dir.relativeFilePath(entry.filePath()));
                if (view.files.size() >= maxFiles || canceled->load())
                    break;
            }
        }
    }
    view.files.sort();
}

static QString field(const QByteArray &line, int count) {
    qsizetype offset = 0;
    for (int i = 0; i < count; ++i) {
        offset = line.indexOf(' ', offset) + 1;
        if (!offset)
            return {};
    }
    return gitName(QByteArrayView(line).sliced(offset));
}

bool Project::changes(Snapshot &view, const QString &prefix) const {
    // The staged paths come from status, while commit verification needs
    // full blob IDs. Only pair these reads if the index stayed unchanged.
    const auto index = prefix.isEmpty() ? stagedIndex() : QByteArray{};
    const auto records = read({"status", "--porcelain=v2", "-z", "--branch", "--no-ahead-behind",
                               "--untracked-files=all", "--ignore-submodules=none", "--renames", "--", "."}).split('\0');
    QString head;
    QMap<QString, QVariantMap> byPath;
    for (int i = 0; i < records.size(); ++i) {
        const auto &record = records[i];
        if (record.startsWith("# branch.head ")) {
            view.branch = gitName(QByteArrayView(record).sliced(14));
            continue;
        }
        if (record.startsWith("# branch.oid ")) {
            head = QString::fromUtf8(record.mid(13));
            continue;
        }
        if (record.isEmpty() || !QByteArrayLiteral("12u?").contains(record[0]))
            continue;
        const bool renamed = record[0] == '2';
        if (!record.isValidUtf8() || (renamed && (i + 1 >= records.size() || !records[i + 1].isValidUtf8())))
            throw Failure{QCoreApplication::translate("Repository", "A Git filename is not valid UTF-8. Changes cannot be read.")};
        const bool untracked = record[0] == '?';
        const bool conflict = record[0] == 'u';
        const auto rawPath = field(record, untracked ? 1 : conflict ? 10 : renamed ? 9 : 8);
        const auto old = renamed ? gitName(records[++i]) : QString();
        const auto path = rawPath.mid(prefix.size());
        if (!rawPath.startsWith(prefix) || !localPath(path))
            continue;
        const auto xy = record.mid(2, 2);
        const bool staged = !untracked && !conflict && xy[0] != '.';
        auto &file = byPath[path];
        if (byPath.size() > maxFiles)
            throw Failure{QCoreApplication::translate("Repository", "More than %1 files changed. Open a smaller project.").arg(maxFiles)};
        file["path"] = path;
        file["name"] = QFileInfo(path).fileName();
        // A cached deletion and an untracked replacement produce two
        // records for one path. Keep the index code regardless of their order.
        if (staged)
            file["status"] = QString::fromLatin1(xy.left(1));
        if (untracked || conflict || xy[1] != '.')
            file["worktreeStatus"] = untracked ? "?" : conflict ? "U" : QString::fromLatin1(xy.right(1));
        file["staged"] = staged || file.value("staged").toBool();
        file["unstaged"] = file.contains("worktreeStatus");
        if (!file.value("staged").toBool())
            file["status"] = file.value("worktreeStatus");
        file["added"] = 0;
        file["removed"] = 0;
        file["binary"] = false;
        if (renamed && old.startsWith(prefix) && localPath(old.mid(prefix.size())))
            file["oldPath"] = old.mid(prefix.size());
    }

    if (view.branch == "(detached)" && commitTarget().ref.isEmpty())
        view.branch = head.left(8);
    view.branches = gitName(read({"for-each-ref", "--format=%(refname:strip=2)", "refs/heads"}))
                        .split('\n', Qt::SkipEmptyParts);
    if (head == "(initial)" && !view.branches.contains(view.branch))
        view.branches.prepend(view.branch);

    if (byPath.isEmpty() && index.isEmpty())
        return true;
    // -z puts the two paths of a rename in separate records. Tabs and newlines
    // in ordinary paths must survive both status and numstat parsing.
    const auto numbers = read(QStringList{"diff", "--numstat", "-z"} + diffFlags +
                              QStringList{head == "(initial)" ? emptyTree() : "HEAD", "--", "."}).split('\0');
    for (int i = 0; i < numbers.size(); ++i) {
        const auto &entry = numbers[i];
        const auto first = entry.indexOf('\t');
        const auto second = entry.indexOf('\t', first + 1);
        if (first < 0 || second < 0)
            continue;
        auto raw = entry.mid(second + 1);
        if (raw.isEmpty() && i + 2 < numbers.size()) {
            i += 2;
            raw = numbers[i];
        }
        auto it = byPath.find(gitName(raw));
        if (it == byPath.end())
            continue;
        (*it)["added"] = entry.left(first).toInt();
        (*it)["removed"] = entry.mid(first + 1, second - first - 1).toInt();
        (*it)["binary"] = entry.startsWith('-');
    }

    bool hasStaged = false;
    qsizetype budget = maxOutput;
    for (auto it = byPath.begin(); it != byPath.end(); ++it) {
        auto &file = it.value();
        hasStaged |= file.value("staged").toBool();
        if (file.value("worktreeStatus") == "?") {
            file["truncated"] = true;
            if (budget > 0 && !canceled->load()) {
                try {
                    const auto bytes = readFile(it.key(), std::min(previewBytes, budget) + 1);
                    budget -= bytes.size();
                    const bool binary = bytes.contains('\0');
                    file["binary"] = binary;
                    file["truncated"] = bytes.size() > previewBytes || budget < 0;
                    if (!binary)
                        file["added"] = bytes.count('\n') + (!bytes.isEmpty() && !bytes.endsWith('\n'));
                } catch (const Failure &) {
                    // A removed or unreadable file does not invalidate other changes.
                }
            }
        }
        view.changes.append(file);
    }
    if (prefix.isEmpty() && (hasStaged || !index.isEmpty())) {
        if (index != stagedIndex())
            return false;
        view.target = commitTarget();
        const auto oid = head == "(initial)" ? QByteArray{} : head.toLatin1();
        const auto label = view.target.ref.isEmpty() ? head.left(8)
            : gitName(QByteArrayView(view.target.ref).sliced(QByteArrayLiteral("refs/heads/").size()));
        if (view.target.oid != oid || view.branch != label)
            throw Failure{QCoreApplication::translate("Repository", "The branch or HEAD has changed. Refresh and review the commit target again.")};
        if (hasStaged)
            view.index = index;
    }
    return true;
}

void Project::commits(Snapshot &view) const {
    if (git({"rev-parse", "--verify", "--quiet", "HEAD"}, {.allowFailure = true}).code)
        return;
    const auto log = read({"log", "-n", "80", "-z", "--no-show-signature", "--encoding=UTF-8",
                           "--format=%H%x00%h%x00%s%x00%an%x00%as", "--", "."}).split('\0');
    for (int i = 0; i + 4 < log.size(); i += 5) {
        view.commits << QVariantMap{{"id", QString::fromLatin1(log[i])}, {"shortId", QString::fromLatin1(log[i + 1])},
                                    {"subject", QString::fromUtf8(log[i + 2])}, {"author", QString::fromUtf8(log[i + 3])},
                                    {"date", QString::fromUtf8(log[i + 4])}};
    }
}

void Project::scan(Snapshot &view) {
    view.directory = dir.absolutePath();
    if (!program.isEmpty())
        view.root = rootPath();
    listFiles(view);
    if (!view.root.isEmpty()) {
        QString prefix = QDir(view.root).relativeFilePath(dir.absolutePath());
        prefix = prefix == "." ? QString() : prefix + '/';
        if (!changes(view, prefix)) {
            // Allow one retry for a concurrent staging operation. Never
            // publish an inconsistent list if the index keeps changing.
            view.changes.clear();
            if (!changes(view, prefix)) {
                view.changes.clear();
                throw Failure{QCoreApplication::translate("Repository", "The index is empty or has changed. Refresh and review the staged files before committing.")};
            }
        }
        commits(view);
    } else if (program.isEmpty()) {
        throw Failure{QCoreApplication::translate("Repository", "Git not found. Check PATH.")};
    }
    if (view.files.size() >= maxFiles)
        throw Failure{QCoreApplication::translate("Repository", "The file list shows up to %1 files, giving priority to changed files.").arg(maxFiles)};
}

} // namespace Git
