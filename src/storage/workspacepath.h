#pragma once

#include <QFileInfo>
#include <filesystem>

namespace WorkspacePath {

// Consolidate alternate spellings only when the volume agrees. A stored
// folder that later becomes a symlink keeps its own history.
inline bool same(const QString &a, const QString &b) {
    if (a == b)
        return true;
    if (a.compare(b, Qt::CaseInsensitive) != 0)
        return false;
    std::error_code error;
    return std::filesystem::equivalent(QFileInfo(a).filesystemFilePath(),
                                       QFileInfo(b).filesystemFilePath(), error);
}

enum class Target { Existing, Creating };

inline bool matchesPrefix(const QString &root, const QString &path, Target target) {
    if (root.isEmpty() || path.size() < root.size()
        || (path.size() > root.size() && path.at(root.size()) != '/'))
        return false;
    // Compare the ancestor, since the old subfolder itself may no longer exist.
    const auto ancestor = path.left(root.size());
    // Until Git creates the directory, hold missing case variants too. Only
    // confirmed aliases can be merged when registering the checkout.
    if (target == Target::Creating && root.compare(ancestor, Qt::CaseInsensitive) == 0
        && !QFileInfo::exists(ancestor))
        return true;
    return same(root, ancestor);
}

inline bool contains(const QString &root, const QString &path, Target target = Target::Existing) {
    if (root.isEmpty() || path.isEmpty())
        return false;
    // Keep protecting the stored location even if the checkout changed it
    // into a link pointing out. A different folder may now link into it too.
    if (matchesPrefix(root, path, target))
        return true;
    QFileInfo current(path);
    for (;;) {
        const auto resolved = current.canonicalFilePath();
        if (!resolved.isEmpty())
            return resolved != path && matchesPrefix(root, resolved, target);
        if (current.isSymLink())
            return matchesPrefix(root, current.symLinkTarget(), target);
        // An omitted subfolder can still have a redirected parent.
        const auto parent = current.absolutePath();
        if (parent == current.filePath())
            return false;
        current.setFile(parent);
    }
}

} // namespace WorkspacePath
