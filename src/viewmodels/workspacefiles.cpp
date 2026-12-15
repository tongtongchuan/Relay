#include "workspacefiles.h"
#include "rendering/preview.h"

#include <QDir>
#include <QDirListing>
#include <QFile>
#include <QFileInfo>
#include <QtConcurrentRun>

namespace {
bool localPath(const QString &path) {
    if (path.isEmpty() || path.contains(QChar::Null) || QDir::fromNativeSeparators(path) != path)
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
}

WorkspaceFiles::WorkspaceFiles() {
    connect(&scanner, &QFutureWatcher<Listing>::finished, this, [this] {
        if (!scanning || scanner.isCanceled())
            return;
        listing = scanner.result();
        scanning = false;
        emit pathsChanged();
        emit busyChanged();
    });
    connect(&reader, &QFutureWatcher<Preview>::finished, this, [this] {
        if (!reading || reader.isCanceled())
            return;
        content = reader.result();
        reading = false;
        emit previewChanged();
        emit busyChanged();
    });
}

WorkspaceFiles::~WorkspaceFiles() {
    scanner.cancel();
    reader.cancel();
}

void WorkspaceFiles::open(const QString &folder) {
    scanner.cancel();
    scanning = false;
    root = folder;
    listing = {};
    inspect({});
    emit pathsChanged();
    refresh();
}

void WorkspaceFiles::refresh() {
    if (root.isEmpty())
        return;
    // Retargeting the watcher disconnects the previous job. Workers only
    // own copies of the paths and can finish after a folder switch.
    scanner.cancel();
    scanning = true;
    scanner.setFuture(QtConcurrent::run(scan, root));
    emit busyChanged();
    if (!selected.isEmpty())
        inspect(selected);
}

void WorkspaceFiles::inspect(const QString &path) {
    reader.cancel();
    selected = path;
    content = {};
    reading = !root.isEmpty() && !selected.isEmpty();
    if (reading)
        reader.setFuture(QtConcurrent::run(readFile, root, selected));
    emit previewChanged();
    emit busyChanged();
}

QVariantMap WorkspaceFiles::preview() const {
    auto data = content.data;
    if (!content.error.isEmpty())
        data["error"] = content.error.message();
    return data;
}

void WorkspaceFiles::retranslate() {
    if (listing.error.source)
        emit pathsChanged();
    if (content.error.source)
        emit previewChanged();
}

void WorkspaceFiles::scan(QPromise<Listing> &promise, const QString &folder) {
    Listing result;
    const QFileInfo info(folder);
    const auto root = info.canonicalFilePath();
    if (root.isEmpty() || !info.isDir() || !info.isReadable()) {
        result.error = {"WorkspaceFiles", QT_TR_NOOP("Cannot read the workspace folder."), {}};
    } else {
        const QDir base(root);
        QStringList pending{base.absolutePath()};
        while (!pending.isEmpty() && result.error.isEmpty()) {
            if (promise.isCanceled())
                return;
            for (const auto &entry : QDirListing(pending.takeLast(), QDirListing::IteratorFlag::IncludeHidden)) {
                if (promise.isCanceled())
                    return;
                if (entry.isSymLink() || entry.fileName().compare(".git", Qt::CaseInsensitive) == 0)
                    continue;
                if (entry.isDir()) {
                    pending.append(entry.filePath());
                } else if (entry.isFile()) {
                    if (result.paths.size() == PreviewLimits::maxFiles) {
                        result.error = {"WorkspaceFiles", QT_TR_NOOP("Only the first %1 files are shown."),
                                        QString::number(PreviewLimits::maxFiles)};
                        break;
                    }
                    result.paths.append(base.relativeFilePath(entry.filePath()));
                }
            }
        }
        result.paths.sort();
    }
    promise.addResult(std::move(result));
}

WorkspaceFiles::Preview WorkspaceFiles::readFile(const QString &folder, const QString &path) {
    Preview result;
    result.data["path"] = path;
    const auto root = QFileInfo(folder).canonicalFilePath();
    // Prefix the root explicitly so a literal ':' on Unix cannot name a Qt resource.
    const QFileInfo info(root + '/' + path);
    if (root.isEmpty() || !localPath(path) || !info.isFile() || info.isSymLink() ||
        info.canonicalFilePath() != info.absoluteFilePath()) {
        result.error = {"WorkspaceFiles", QT_TR_NOOP("Only regular files within the workspace can be previewed."), {}};
        return result;
    }
    QFile file(info.filePath());
    if (!file.open(QIODevice::ReadOnly)) {
        result.error.detail = file.errorString();
        return result;
    }
    auto bytes = file.read(PreviewLimits::maxBytes + 1);
    if (file.error() != QFileDevice::NoError) {
        result.error.detail = file.errorString();
        return result;
    }
    bool truncated = bytes.size() > PreviewLimits::maxBytes;
    bytes.truncate(PreviewLimits::maxBytes);
    const bool binary = bytes.contains('\0');
    PreviewLimits::limitLines(bytes, truncated);
    result.data["text"] = binary ? QString() : QString::fromUtf8(bytes);
    result.data["binary"] = binary;
    result.data["truncated"] = truncated;
    return result;
}
