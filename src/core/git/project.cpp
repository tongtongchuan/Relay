#include "project_p.h"
#include "rendering/diff/review.h"

#include <QCoreApplication>
#include <QElapsedTimer>
#include <QProcess>
#include <QStandardPaths>

namespace Git {

const QStringList Project::diffFlags{"--no-ext-diff", "--no-textconv", "--no-color", "--relative",
                                    "--ignore-submodules=none", "--submodule=short", "--find-renames",
                                    "--src-prefix=a/", "--dst-prefix=b/"};

Project::Project(const QString &directory, Stop stop)
    : canceled(std::move(stop)), program(QStandardPaths::findExecutable("git")) {
    const QFileInfo info(directory);
    const auto canonical = info.canonicalFilePath();
    if (!info.isDir() || canonical.isEmpty())
        throw Failure{QT_TRANSLATE_NOOP("Repository", "Workspace folder not found.")};
    dir.setPath(canonical);
}

Result Project::run(const QString &directory, const Snapshot &previous, const Request &request, Stop stop) {
    Result result;
    try {
        Project project(directory, std::move(stop));
        if (request.action == Action::Scan)
            project.scan(result.snapshot);
        else if (project.dir.absolutePath() != previous.directory)
            throw Failure{QT_TRANSLATE_NOOP("Repository", "The repository changed. Refresh and try again.")};
        else if (request.action == Action::Inspect)
            result.preview = project.inspect(request, previous.change(request.path));
        else
            return project.write(request, previous);
    } catch (const Failure &failure) {
        result.error = failure;
    }
    return result;
}

bool Project::localPath(const QString &path) {
    if (path.contains(QChar::Null) || QDir::fromNativeSeparators(path) != path)
        return false;
#ifdef Q_OS_WIN
    if (path.contains(':'))
        return false;
#endif
    for (const auto &part : path.split('/')) {
        if (part.isEmpty() || part == ".." || part == "." || part.compare(".git", Qt::CaseInsensitive) == 0)
            return false;
    }
    return true;
}

Project::Output Project::git(const QStringList &args, const Options &options) const {
    if (canceled->load())
        throw Failure{};
    if (program.isEmpty())
        throw Failure{QT_TRANSLATE_NOOP("Repository", "Git not found. Check PATH.")};

    auto env = QProcessEnvironment::systemEnvironment();
    // An IDE launched from a Git hook must never inherit that hook's target.
    for (auto key : {"GIT_DIR", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_WORK_TREE",
                     "GIT_OBJECT_DIRECTORY", "GIT_PREFIX", "GIT_EXTERNAL_DIFF", "GIT_GLOB_PATHSPECS",
                     "GIT_NOGLOB_PATHSPECS", "GIT_ICASE_PATHSPECS"})
        env.remove(key);
    env.insert("GIT_TERMINAL_PROMPT", "0");
    env.insert("GIT_NO_LAZY_FETCH", "1");
    env.insert("GIT_ALLOW_PROTOCOL", "");
    env.insert("GIT_LFS_SKIP_SMUDGE", "1");
    if (!options.write)
        env.insert("GIT_OPTIONAL_LOCKS", "0");
    QProcess process;
    process.setWorkingDirectory(dir.absolutePath());
    process.setProcessEnvironment(env);
    process.start(program, QStringList{"--no-pager", "--literal-pathspecs", "-c", "core.fsmonitor=false",
                                       "-c", "color.ui=false", "-c", "core.quotePath=false"} + args);
    if (!process.waitForStarted(5000))
        throw Failure{QT_TRANSLATE_NOOP("Repository", "Could not start Git. %1"), process.errorString()};
    if (!options.input.isEmpty())
        process.write(options.input);
    process.closeWriteChannel();

    const auto limit = options.preview ? Review::previewBytes : maxOutput;
    QElapsedTimer timer;
    timer.start();
    Output output;
    QByteArray error;
    do {
        process.waitForReadyRead(50);
        output.bytes += process.readAllStandardOutput();
        error = (error + process.readAllStandardError()).right(2048);
        output.truncated = output.bytes.size() > limit;
        const bool timeout = timer.elapsed() > (options.write ? 120000 : 20000);
        if (canceled->load() || timeout || (output.truncated && !options.write)) {
            if (process.state() != QProcess::NotRunning) {
                process.kill();
                process.waitForFinished(2000);
            }
            if (canceled->load())
                throw Failure{};
            if (timeout)
                throw Failure{QT_TRANSLATE_NOOP("Repository", "Git timed out. Refresh and try again.")};
            if (!options.preview)
                throw Failure{QT_TRANSLATE_NOOP("Repository", "Git output is too large. Open a smaller folder.")};
            output.bytes.truncate(limit);
            return output;
        }
        output.bytes.truncate(limit);
    } while (process.state() != QProcess::NotRunning);
    output.code = process.exitCode();
    if (process.exitStatus() != QProcess::NormalExit || (output.code && !options.allowFailure)) {
        const auto message = QString::fromUtf8(error).trimmed();
        if (message.isEmpty())
            throw Failure{QT_TRANSLATE_NOOP("Repository", "Git operation failed.")};
        throw Failure{nullptr, message};
    }
    return output;
}

QString Project::rootPath() const {
    auto output = git({"rev-parse", "--show-toplevel"}, {.allowFailure = true});
    if (output.code) {
        if (QFileInfo::exists(dir.filePath(".git")))
            throw Failure{QT_TRANSLATE_NOOP("Repository", "Could not read the repository. Check the Git configuration and directory permissions.")};
        return {};
    }
    if (output.bytes.endsWith('\n'))
        output.bytes.chop(1);
    return QFileInfo(QString::fromUtf8(output.bytes)).canonicalFilePath();
}

QString Project::emptyTree() const {
    // The unborn branch still has separate index and working tree versions.
    // Let Git compute the empty tree ID for both SHA-1 and SHA-256 repositories.
    return QString::fromLatin1(read({"hash-object", "-t", "tree", "--stdin"}).trimmed());
}

CommitTarget Project::commitTarget() const {
    const auto ref = git({"symbolic-ref", "--quiet", "HEAD"}, {.allowFailure = true});
    const auto head = git({"rev-parse", "--verify", "--quiet", "HEAD"}, {.allowFailure = true});
    if (ref.code > 1 || head.code > 1 || (ref.code && head.code)
        || (!ref.code && !ref.bytes.startsWith("refs/heads/")))
        throw Failure{QT_TRANSLATE_NOOP("Repository", "Cannot verify Git HEAD. Refresh and try again.")};
    return {ref.bytes.trimmed(), head.bytes.trimmed()};
}

QByteArray Project::stagedIndex() const {
    // Git signs staged gitlinks even if display preferences hide submodules.
    return read({"diff", "--cached", "--raw", "-z", "--no-abbrev", "--no-renames", "--no-ext-diff",
                 "--no-textconv", "--ignore-submodules=none", "--", "."});
}

// --literal-pathspecs disables globbing, but a directory still selects all of
// its descendants. Refuse a stale file action if either the working tree or
// the index now contains a directory at that exact name. Gitlinks are files
// in the index even when their submodule checkout is a directory on disk.
void Project::verifyFile(const QString &path) const {
    const Failure stale{QT_TRANSLATE_NOOP("Repository", "The file is no longer in Changes. Please refresh.")};
    if (!localPath(path))
        throw stale;
    const auto entries = read({"ls-files", "--stage", "-z", "--", path});
    const QFileInfo item(dir.absolutePath() + '/' + path);
    if (!item.isSymLink() && item.isDir() && !entries.startsWith("160000 "))
        throw stale;
    for (const auto &entry : entries.split('\0')) {
        if (!entry.isEmpty() && entry.mid(entry.indexOf('\t') + 1) != path.toUtf8())
            throw stale;
    }
}

QString Snapshot::worktreePath(QString branch) const {
    // The repository root is canonical. Treat a leading ':' in its name literally.
    return QDir::cleanPath(root + '-' + branch.replace('/', '-'));
}

bool Project::matchesWorktree(const QString &target, const QString &branch) const {
    const QFileInfo marker(target + "/.git");
    if (QFileInfo(target).isSymLink() || marker.isSymLink() || !marker.isFile())
        return false;
    try {
        // Git 2.28 may return a path relative to the directory it ran in.
        const auto commonDirectory = [this](const QString &directory) {
            auto path = read({"-C", directory, "rev-parse", "--git-common-dir"});
            if (path.endsWith('\n'))
                path.chop(1);
            return QFileInfo(QDir(directory), QString::fromUtf8(path)).canonicalFilePath();
        };
        const auto source = commonDirectory(dir.absolutePath());
        return !source.isEmpty() && source == commonDirectory(target)
            && read({"-C", target, "symbolic-ref", "--quiet", "HEAD"}).trimmed() == "refs/heads/" + branch.toUtf8();
    } catch (const Failure &) {
        // A failed identity check must not replace the original add error.
        return false;
    }
}

Result Project::write(const Request &request, const Snapshot &previous) const {
    const auto &root = previous.root;
    if (root.isEmpty() || rootPath() != root)
        throw Failure{QT_TRANSLATE_NOOP("Repository", "The repository changed. Refresh and try again.")};

    if (request.action == Action::Worktree) {
        const QString branch = request.path;
        if (branch.isEmpty() || branch.startsWith('-') || branch.contains("@{") || branch.contains(QChar::Null)
            || git({"check-ref-format", "--branch", branch}, {.allowFailure = true}).code)
            throw Failure{QT_TRANSLATE_NOOP("Repository", "Invalid Git branch name.")};
        const auto target = previous.worktreePath(branch);
        if (QFileInfo(root).isRoot() || QFileInfo::exists(target) || QFileInfo(target).isSymLink())
            throw Failure{QT_TRANSLATE_NOOP("Repository", "Choose another branch for the worktree. The target path is unavailable. %1"), target};

        QStringList args{"worktree", "add", "--no-guess-remote"};
        if (git({"show-ref", "--quiet", "--verify", "refs/heads/" + branch}, {.allowFailure = true}).code)
            args << "--no-track" << "-b" << branch << "--" << target << "HEAD";
        else
            args << "--" << target << branch;
        Result result;
        try {
            git(args, {.write = true});
        } catch (const Failure &failure) {
            // A failing hook can leave our checkout behind. A competing
            // worktree add can also claim the path after the absence check.
            if (!matchesWorktree(target, branch))
                throw;
            result.error = failure;
        }
        result.worktree = target;
        return result;
    }

    if (request.action == Action::Commit) {
        if (dir.absolutePath() != root)
            throw Failure{QT_TRANSLATE_NOOP("Repository", "Open the repository root to review all staged changes before committing.")};
        const auto message = request.path.trimmed();
        if (message.isEmpty() || message.contains(QChar::Null))
            throw Failure{QT_TRANSLATE_NOOP("Repository", "Enter a valid commit message.")};
        if (previous.index.isEmpty() || previous.index != stagedIndex())
            throw Failure{QT_TRANSLATE_NOOP("Repository", "The index is empty or has changed. Refresh and review the staged files before committing.")};
        if (previous.target != commitTarget())
            throw Failure{QT_TRANSLATE_NOOP("Repository", "The branch or HEAD has changed. Refresh and review the commit target again.")};
        // Never fall back to an unsigned commit if the user's signer is unavailable.
        git({"-c", "gpg.format=openpgp", "commit", "-S", "--file=-"},
            {.write = true, .input = message.toUtf8()});
        return {};
    }

    const auto change = previous.change(request.path);
    if (change.isEmpty())
        throw Failure{QT_TRANSLATE_NOOP("Repository", "The file is no longer in Changes. Please refresh.")};
    verifyFile(request.path);
    QStringList args;
    if (request.action == Action::Stage) {
        args = {"add", "--", request.path};
    } else {
        if (git({"rev-parse", "--verify", "--quiet", "HEAD"}, {.allowFailure = true}).code)
            args = {"rm", "--cached", "--", request.path};
        else
            args = {"restore", "--staged", "--", request.path};
        const auto oldPath = change.value("oldPath").toString();
        if (!oldPath.isEmpty()) {
            verifyFile(oldPath);
            args << oldPath;
        }
    }
    git(args, {.write = true});
    return {};
}

} // namespace Git
