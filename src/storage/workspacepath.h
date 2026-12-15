#pragma once

#include <QFileInfo>
#include <filesystem>

namespace WorkspacePath {

// Stored paths are absolute and canonical. The spelling of a directory can
// change when a checkout replaces it on a case-insensitive volume.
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

inline bool contains(const QString &root, const QString &path, Target target = Target::Existing) {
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

} // namespace WorkspacePath
