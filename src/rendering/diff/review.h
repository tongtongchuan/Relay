#pragma once
#include <QVariantList>

namespace Review {
inline constexpr qsizetype maxFiles = 30000;
inline constexpr qsizetype previewBytes = 512 * 1024;
inline constexpr int previewLines = 6000;
void limitLines(QByteArray &bytes, bool &truncated);

// The index retains a single copy of the raw patch. Only an opened file
// acquires a bounded list of line maps for rendering.
class Patch {
public:
    explicit Patch(const QString &diff = {});
    QVariantList changes() const { return summary; }
    QVariantMap inspect(const QString &path) const;
    bool limited() const { return capped; }
private:
    QString text;
    QVariantList summary;
    QHash<QString, QPair<qsizetype, qsizetype>> ranges;
    bool capped = false;
};

// Each change keeps the original patch, display rows, line counts and paths.
// Status is one of modified, added, deleted, renamed, copied. A binary or
// mode-only change is valid even when it has no display rows.
QVariantList files(const QString &diff);
// The file path is optional. Unknown languages use language-neutral highlighting.
QString highlight(const QString &line, const QString &path = {});
}
