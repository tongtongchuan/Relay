#pragma once

#include "core/uitext.h"
#include <QFutureWatcher>
#include <QPromise>
#include <QVariantMap>

// The file browser and composer share one list of paths relative to the active folder.
class WorkspaceFiles final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QStringList paths READ paths NOTIFY pathsChanged)
    Q_PROPERTY(QString error READ error NOTIFY pathsChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QVariantMap preview READ preview NOTIFY previewChanged)

public:
    WorkspaceFiles();
    ~WorkspaceFiles() override;
    QString directory() const { return root; }
    QStringList paths() const { return listing.paths; }
    QString error() const { return listing.error.message(); }
    bool busy() const { return scanning || reading; }
    QVariantMap preview() const;
    void open(const QString &folder);
    void retranslate();
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void inspect(const QString &path);

signals:
    void pathsChanged();
    void busyChanged();
    void previewChanged();

private:
    struct Listing {
        QStringList paths;
        UiText error;
    };
    struct Preview {
        QVariantMap data;
        UiText error;
    };
    static void scan(QPromise<Listing> &promise, const QString &folder);
    static Preview readFile(const QString &folder, const QString &path);

    QString root, selected;
    Listing listing;
    Preview content;
    QFutureWatcher<Listing> scanner;
    QFutureWatcher<Preview> reader;
    bool scanning = false;
    bool reading = false;
};
