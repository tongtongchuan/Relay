#pragma once

#include <QAbstractListModel>
#include <memory>

// A flat projection of a repository tree for a virtualized QML ListView.
// Paths are relative to one project. Load an empty snapshot when detaching it.
class FileTree : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(QString filter READ filter WRITE setFilter NOTIFY filterChanged)
public:
    explicit FileTree(QObject *parent = nullptr);
    ~FileTree() override;

    int rowCount(const QModelIndex &parent = {}) const override;
    QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override;
    QHash<int, QByteArray> roleNames() const override;

    QString filter() const;
    void setFilter(const QString &filter);
    // The mode matches Repository::inspect so status badges describe the displayed patch.
    Q_INVOKABLE void load(const QStringList &files, const QVariantList &changes, const QString &mode);
    Q_INVOKABLE void toggle(int row);
    Q_INVOKABLE void collapseAll();
    Q_INVOKABLE void expandAll();

signals:
    void filterChanged();

private:
    void setAllExpanded(bool expanded);
    struct State;
    std::unique_ptr<State> state;
};
