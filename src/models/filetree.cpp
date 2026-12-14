#include "filetree.h"
#include "rendering/diff/review.h"
#include <QSet>

#include <QDir>
#include <QStringTokenizer>
#include <algorithm>
#include <limits>

namespace {
enum Role { Name = Qt::UserRole + 1, Path, Depth, Folder, Expanded, Status, Added, Removed, Staged, Unstaged, Binary };

struct Change {
    QString status;
    int added = 0;
    int removed = 0;
    bool staged = false;
    bool unstaged = false;
    bool binary = false;

    static Change from(const QVariantMap &change, const QString &mode) {
        static const QHash<QString, QString> patchCodes{
            {"added", "A"}, {"deleted", "D"}, {"modified", "M"}, {"renamed", "R"}, {"copied", "C"}};
        const auto worktree = change.value("worktreeStatus").toString();
        const bool showWorktree = mode == "file" || mode == "unstaged" || (mode != "staged" && worktree == "?");
        const auto raw = showWorktree && !worktree.isEmpty() ? worktree : change.value("status").toString();
        return {patchCodes.value(raw, raw), change.value("added").toInt(), change.value("removed").toInt(),
                change.value("staged").toBool(), change.value("unstaged").toBool(), change.value("binary").toBool()};
    }

    void include(const Change &other) {
        auto sum = [](int a, int b) {
            return int(std::clamp<qint64>(qint64(a) + b, 0, std::numeric_limits<int>::max()));
        };
        added = sum(added, other.added);
        removed = sum(removed, other.removed);
        staged |= other.staged;
        unstaged |= other.unstaged;
        binary |= other.binary;
        if (status.isEmpty() || other.status == "U")
            status = other.status;
        else if (!other.status.isEmpty() && other.status != status && status != "U")
            status = "M";
    }
};

struct Node {
    QString path;
    QString name;
    Change change{};
    QList<int> children{};
    qsizetype prefixLength = 0;
    int depth = -1;
    bool matches = true;

    bool folder() const { return !children.isEmpty(); }

    // A compact label can split when a sibling is added. Keep the toggle
    // attached to the first directory in the chain across such refreshes.
    QString expansionKey() const {
        const auto slash = name.indexOf('/');
        return slash < 0 ? path : path.first(path.size() - name.size() + slash);
    }
};

// Compare number runs as strings so platform collation, locale and integer
// limits cannot change the ordering of generated file names.
bool digit(QChar c) { return c >= u'0' && c <= u'9'; }

QStringView numberRun(QStringView &text) {
    qsizetype length = 1;
    while (length < text.size() && digit(text[length]))
        ++length;
    auto run = text.first(length);
    text = text.sliced(length);
    while (run.size() > 1 && run.front() == u'0')
        run = run.sliced(1);
    return run;
}

bool byName(const Node &left, const Node &right) {
    if (left.folder() != right.folder())
        return left.folder();
    QStringView a(left.name), b(right.name);
    while (!a.isEmpty() && !b.isEmpty()) {
        if (digit(a.front()) && digit(b.front())) {
            const auto x = numberRun(a);
            const auto y = numberRun(b);
            if (x.size() != y.size())
                return x.size() < y.size();
            if (x != y)
                return x < y;
        } else {
            const auto x = a.front().toCaseFolded();
            const auto y = b.front().toCaseFolded();
            if (x != y)
                return x < y;
            a = a.sliced(1);
            b = b.sliced(1);
        }
    }
    return !b.isEmpty() || (a.isEmpty() && left.name < right.name);
}

QList<Node> tree(const QStringList &files, const QVariantList &changes, const QString &mode) {
    const bool changesOnly = mode != "file";
    QHash<QString, Change> leaves;
    // Git status and the file scan have separate limits. Reserve room for
    // changed files first, even when they lie outside the scan's first page.
    leaves.reserve(std::min(Review::maxFiles, changes.size() + (changesOnly ? 0 : files.size())));
    QSet<QString> deleted;
    for (const auto &value : changes) {
        const auto change = value.toMap();
        const auto path = QDir::fromNativeSeparators(change.value("path").toString());
        const auto summary = Change::from(change, mode);
        if (!changesOnly && summary.status == "D") {
            deleted.insert(path);
            leaves.remove(path);
        } else if (leaves.size() < Review::maxFiles || leaves.contains(path)) {
            leaves.insert(path, summary);
        }
    }
    if (!changesOnly) {
        for (const auto &file : files) {
            if (leaves.size() >= Review::maxFiles)
                break;
            const auto path = QDir::fromNativeSeparators(file);
            if (!deleted.contains(path) && !leaves.contains(path))
                leaves.insert(path, Change{});
        }
    }

    // Parents precede children in the arena. No recursion is needed for
    // inserting, aggregating, filtering or traversing very deep paths.
    QList<Node> nodes(1);
    nodes.reserve(leaves.size() + 1);
    // These views point into the immutable leaves table for this build.
    // Index by (parent, segment) to avoid copying every prefix of deep paths.
    QHash<QPair<int, QStringView>, int> directories;
    QHash<QStringView, int> parents;
    auto directory = [&](const QString &file, qsizetype slash) {
        const auto path = QStringView(file).first(slash);
        const int existing = parents.value(path, -1);
        if (existing >= 0)
            return existing;
        int parent = 0;
        qsizetype length = 0;
        for (const auto part : path.tokenize(u'/')) {
            length += part.size();
            const auto key = qMakePair(parent, part);
            int id = directories.value(key, -1);
            if (id < 0) {
                id = int(nodes.size());
                directories.insert(key, id);
                nodes[parent].children.append(id);
                nodes.append(Node{file, part.toString()});
                nodes.last().prefixLength = length;
            }
            parent = id;
            ++length;
        }
        parents.insert(path, parent);
        return parent;
    };
    for (auto it = leaves.cbegin(); it != leaves.cend(); ++it) {
        const auto &path = it.key();
        if (path.isEmpty() || path.startsWith('/') || path.endsWith('/') || path.contains(QChar::Null)
            || path == "." || path == ".." || path.startsWith("../") || QDir::cleanPath(path) != path)
            continue;
        const auto slash = path.lastIndexOf('/');
        const int parent = slash < 0 ? 0 : directory(path, slash);
        nodes[parent].children.append(int(nodes.size()));
        nodes.append(Node{path, path.sliced(slash + 1), it.value()});
    }

    for (int i = int(nodes.size()) - 1; i >= 0; --i) {
        auto &node = nodes[i];
        if (!node.folder())
            continue;
        for (const int child : std::as_const(node.children))
            node.change.include(nodes.at(child).change);
        if (i && node.children.size() == 1 && nodes.at(node.children.first()).folder()) {
            auto &only = nodes[node.children.first()];
            node.prefixLength = only.prefixLength;
            node.children = std::move(only.children);
            only = {};
        } else {
            std::sort(node.children.begin(), node.children.end(),
                      [&](int a, int b) { return byName(nodes.at(a), nodes.at(b)); });
        }
    }
    // Sort by individual directory names first, then derive compact labels
    // only for reachable nodes. The invisible root always has depth -1.
    for (const auto &parent : std::as_const(nodes)) {
        for (const int child : parent.children) {
            auto &node = nodes[child];
            node.depth = parent.depth + 1;
            if (node.folder()) {
                node.path = node.path.first(node.prefixLength);
                node.name = node.path.sliced(parent.path.isEmpty() ? 0 : parent.path.size() + 1);
            }
        }
    }
    return nodes;
}

struct Expansion {
    enum Mode { Root, All, None } mode;
    QHash<QString, bool> overrides{};

    bool open(const Node &node) const {
        const bool initial = mode == All || (mode == Root && node.depth == 0);
        return overrides.isEmpty() ? initial : overrides.value(node.expansionKey(), initial);
    }
};
}

struct FileTree::State {
    QList<Node> nodes;
    QList<int> rows;
    QString filter;
    bool changesOnly = false;
    Expansion files{Expansion::Root}, changes{Expansion::All}, search{Expansion::All};

    Expansion &view() {
        return filter.isEmpty() ? (changesOnly ? changes : files) : search;
    }

    void match() {
        for (int i = int(nodes.size()) - 1; i > 0; --i) {
            auto &node = nodes[i];
            if (node.depth < 0)
                continue;
            if (filter.isEmpty())
                node.matches = true;
            else if (!node.folder())
                node.matches = node.path.contains(filter, Qt::CaseInsensitive);
            else
                node.matches = std::any_of(node.children.cbegin(), node.children.cend(),
                                           [&](int child) { return nodes.at(child).matches; });
        }
    }

    QList<int> visible() {
        QList<int> result;
        if (nodes.isEmpty())
            return result;
        const auto &expansion = view();
        QList<int> pending{0};
        while (!pending.isEmpty()) {
            const int id = pending.takeLast();
            const auto &node = nodes.at(id);
            if (!node.matches)
                continue;
            if (id)
                result.append(id);
            if (id && (!node.folder() || !expansion.open(node)))
                continue;
            for (auto it = node.children.crbegin(); it != node.children.crend(); ++it)
                pending.append(*it);
        }
        return result;
    }
};

FileTree::FileTree(QObject *parent) : QAbstractListModel(parent), state(std::make_unique<State>()) {}
FileTree::~FileTree() = default;

QHash<int, QByteArray> FileTree::roleNames() const {
    return {{Name, "name"}, {Path, "path"}, {Depth, "depth"}, {Folder, "folder"}, {Expanded, "expanded"},
            {Status, "status"}, {Added, "added"}, {Removed, "removed"}, {Staged, "staged"},
            {Unstaged, "unstaged"}, {Binary, "binary"}};
}

int FileTree::rowCount(const QModelIndex &parent) const {
    return parent.isValid() ? 0 : int(state->rows.size());
}

QVariant FileTree::data(const QModelIndex &index, int role) const {
    if (!index.isValid() || index.model() != this || index.column() != 0 || index.row() >= rowCount())
        return {};
    const auto &node = state->nodes.at(state->rows.at(index.row()));
    switch (role) {
    case Qt::DisplayRole:
    case Name: return node.name;
    case Path: return node.path;
    case Depth: return node.depth;
    case Folder: return node.folder();
    case Expanded: return node.folder() && state->view().open(node);
    case Status: return node.change.status;
    case Added: return node.change.added;
    case Removed: return node.change.removed;
    case Staged: return node.change.staged;
    case Unstaged: return node.change.unstaged;
    case Binary: return node.change.binary;
    default: return {};
    }
}

QString FileTree::filter() const { return state->filter; }

void FileTree::setFilter(const QString &filter) {
    if (state->filter == filter)
        return;
    beginResetModel();
    state->filter = filter;
    state->search = {Expansion::All};
    state->match();
    state->rows = state->visible();
    endResetModel();
    emit filterChanged();
}

void FileTree::load(const QStringList &files, const QVariantList &changes, const QString &mode) {
    auto nodes = tree(files, changes, mode);
    beginResetModel();
    if (files.isEmpty() && changes.isEmpty()) {
        state->files = {Expansion::Root};
        state->changes = state->search = {Expansion::All};
    }
    state->changesOnly = mode != "file";
    state->nodes = std::move(nodes);
    state->match();
    state->rows = state->visible();
    endResetModel();
}

void FileTree::toggle(int row) {
    if (row < 0 || row >= rowCount())
        return;
    const auto &node = state->nodes.at(state->rows.at(row));
    if (!node.folder())
        return;

    auto &view = state->view();
    view.overrides.insert(node.expansionKey(), !view.open(node));
    auto rows = state->visible();
    const int delta = int(rows.size()) - rowCount();
    // Keep the ListView's current scroll position and unaffected delegates.
    if (delta > 0) {
        beginInsertRows({}, row + 1, row + delta);
        state->rows = std::move(rows);
        endInsertRows();
    } else if (delta < 0) {
        beginRemoveRows({}, row + 1, row - delta);
        state->rows = std::move(rows);
        endRemoveRows();
    }
    emit dataChanged(index(row), index(row), {Expanded});
}

void FileTree::setAllExpanded(bool expanded) {
    beginResetModel();
    state->view() = {expanded ? Expansion::All : Expansion::None};
    state->rows = state->visible();
    endResetModel();
}

void FileTree::collapseAll() { setAllExpanded(false); }
void FileTree::expandAll() { setAllExpanded(true); }
