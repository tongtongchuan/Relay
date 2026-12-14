#pragma once
#include <QMap>
#include <QString>

// A single agent turn can report many successful edits. Keep consecutive
// hunks for a file under one header so the review index sees a single path.
class EditPatches {
public:
    void patch(const QString &directory, const QString &file, const QString &unified);
    void replace(const QString &directory, const QString &file, const QString &before,
                 const QString &after);
    bool pending() const { return changed; }
    QString snapshot();
    bool limited() const { return omitted; }

private:
    void add(const QString &path, const QString &header, QStringView hunks);
    QMap<QString, QString> files;
    qsizetype size = 0;
    bool changed = false;
    bool omitted = false;
};
