#include "rendering/diff/review.h"
#include "rendering/markdown/transcript.h"
#include "rendering/preview.h"
#include <QTest>
#include <QTextBlock>
#include <QTextDocument>
#include <QTextList>
#include <QTextTable>

class TranscriptTests final : public QObject {
    Q_OBJECT

private slots:
    void fileBoundaries() {
        QVERIFY(Review::files("").isEmpty());
        QVERIFY(Review::files("no diff\n").isEmpty());
        const QString first = "--- a/src/two words.txt\t2026-01-01\r\n+++ b/src/two words.txt\t2026-01-02\r\n"
                              "@@ -42,2 +50,2 @@ func\r\n retained\r\n--- removed\r\n+++ added\r\n"
                              "\\ No newline at end of file\r\n";
        const QString last = "--- a/old.md\n+++ /dev/null\n@@ -12 +0,0 @@\n-deleted";
        const auto files = Review::files(first + last);
        QCOMPARE(files.size(), 2);
        const auto modified = files.first().toMap();
        QCOMPARE(modified["patch"].toString(), first);
        QCOMPARE(modified["name"].toString(), "two words.txt");
        QCOMPARE(modified["status"].toString(), "modified");
        QCOMPARE(modified["added"].toInt(), 1);
        QCOMPARE(modified["removed"].toInt(), 1);
        const auto lines = modified["lines"].toList();
        QCOMPARE(lines.size(), 4);
        QCOMPARE(lines.at(0).toMap()["sign"].toString(), "@");
        QCOMPARE(lines.at(1).toMap()["old"].toString(), "42");
        QCOMPARE(lines.at(1).toMap()["number"].toString(), "50");
        QCOMPARE(lines.at(2).toMap()["text"].toString(), "-- removed");
        QCOMPARE(lines.at(2).toMap()["old"].toString(), "43");
        QCOMPARE(lines.at(2).toMap()["number"].toString(), "");
        QCOMPARE(lines.at(3).toMap()["text"].toString(), "++ added");
        QCOMPARE(lines.at(3).toMap()["old"].toString(), "");
        QCOMPARE(lines.at(3).toMap()["number"].toString(), "51");
        const auto deleted = files.last().toMap();
        QCOMPARE(deleted["patch"].toString(), last);
        QCOMPARE(deleted["status"].toString(), "deleted");
        QCOMPARE(deleted["path"].toString(), "old.md");
    }

    void gitMetadata() {
        const auto files = Review::files(
            "diff --git a/file b/file\n"
            "new file mode 100644\n"
            "--- /dev/null\n"
            "+++ b/file\n"
            "@@ -0,0 +1,3 @@\n"
            "+one\n"
            "+\n"
            "+three\n"
            "diff --git \"a/\\345\\214\\226\\t\\\".png\" \"b/\\345\\214\\226\\t\\\".png\"\n"
            "deleted file mode 100644\n"
            "Binary files \"a/\\345\\214\\226\\t\\\".png\" and /dev/null differ\n"
            "diff --git a/dir b/data b/dir b/data\n"
            "old mode 100644\n"
            "new mode 100755\n"
            "diff --git a/src/old file b/src/new file\n"
            "similarity index 100%\n"
            "rename from src/old file\n"
            "rename to src/new file\n"
            "diff --git a/src/a b/src/b\n"
            "similarity index 100%\n"
            "copy from src/a\n"
            "copy to src/b\n"
            "diff --git a/new.bin b/new.bin\n"
            "new file mode 100644\n"
            "GIT binary patch\n"
            "literal 12\n");
        QCOMPARE(files.size(), 6);
        const auto added = files[0].toMap();
        QCOMPARE(added["status"].toString(), "added");
        QCOMPARE(added["added"].toInt(), 3);
        QCOMPARE(added["lines"].toList()[2].toMap()["number"].toString(), "2");
        QVERIFY(added["oldPath"].toString().isEmpty());
        const auto deleted = files[1].toMap();
        QCOMPARE(deleted["path"].toString(), "化\t\".png");
        QCOMPARE(deleted["status"].toString(), "deleted");
        QVERIFY(deleted["binary"].toBool());
        QVERIFY(deleted["lines"].toList().isEmpty());
        QCOMPARE(files[2].toMap()["path"].toString(), "dir b/data");
        const auto renamed = files[3].toMap();
        QCOMPARE(renamed["status"].toString(), "renamed");
        QCOMPARE(renamed["path"].toString(), "src/new file");
        QCOMPARE(renamed["oldPath"].toString(), "src/old file");
        QCOMPARE(files[4].toMap()["status"].toString(), "copied");
        QCOMPARE(files[4].toMap()["oldPath"].toString(), "src/a");
        QCOMPARE(files[4].toMap()["path"].toString(), "src/b");
        QVERIFY(files[5].toMap()["binary"].toBool());
        QCOMPARE(files[5].toMap()["status"].toString(), "added");
    }

    void multipleHunksAndIncompletePreview() {
        const auto files = Review::files("diff --git a/test b/test\n--- a/test\n+++ b/test\n"
                                         "@@ -1 +1 @@ first\n-a\n+b\n@@ -10,20 +11,20 @@ second\n c\n+partial");
        QCOMPARE(files.size(), 1);
        const auto lines = files.front().toMap()["lines"].toList();
        QCOMPARE(lines.size(), 6);
        QCOMPARE(lines[3].toMap()["sign"].toString(), "@");
        QCOMPARE(lines[4].toMap()["old"].toString(), "10");
        QCOMPARE(lines[4].toMap()["number"].toString(), "11");
        QCOMPARE(lines[5].toMap()["number"].toString(), "12");
    }

    void boundedPreview() {
        const QString patch = "--- /dev/null\n+++ b/中文.md\n@@ -0,0 +1,100000 @@\n" + QString("+line\n").repeated(6000);
        const auto files = Review::files(patch);
        QCOMPARE(files.size(), 1);
        const auto file = files.front().toMap();
        QCOMPARE(file["path"].toString(), "中文.md");
        QCOMPARE(file["added"].toInt(), 6000);
        QCOMPARE(file["lines"].toList().last().toMap()["number"].toString(), "6000");
    }

    void hugeSessionPatch() {
        const QString first = "diff --git a/large.log b/large.log\n--- /dev/null\n+++ b/large.log\n"
                              "@@ -0,0 +1,150000 @@\n" + QString("+12345\n").repeated(150000);
        const QString second = "diff --git a/tmp.c b/tmp.c\n--- a/tmp.c\n+++ b/tmp.c\n@@ -1 +1 @@\n-a\n+b\n";
        Review::Patch patch(first + second);
        const auto summary = patch.changes();
        QCOMPARE(summary.size(), 2);
        QCOMPARE(summary[0].toMap()["added"].toInt(), 150000);
        QVERIFY(!summary[0].toMap().contains("lines"));
        QVERIFY(!summary[0].toMap().contains("patch"));
        const auto large = patch.inspect("large.log");
        QVERIFY(large["truncated"].toBool());
        QVERIFY(large["lines"].toList().size() <= PreviewLimits::maxLines);
        QVERIFY(large["text"].toString().size() <= PreviewLimits::maxBytes);
        const auto small = patch.inspect("tmp.c");
        QCOMPARE(small["text"].toString(), second);
        QCOMPARE(small["lines"].toList().size(), 3);
        QVERIFY(!small["truncated"].toBool());
        QVERIFY(patch.inspect("missing").isEmpty());
    }

    void codeHighlight() {
        const QString source = "    const auto msg = \"<img src=x> 中文 & 🦊\"; // note";
        for (const auto &path : {"", "sample.cpp", "src/app.tsx", "unknown.xyzabc"}) {
            const auto html = Review::highlight(source, path);
            QVERIFY(html.contains("<font color="));
            QVERIFY(!html.contains("<img"));
            QTextDocument doc;
            doc.setHtml(html);
            QCOMPARE(doc.toPlainText(), source);
        }
        const QString minified = QString("const value = '<div>'").repeated(500);
        const auto html = Review::highlight(minified, "bundle.js");
        QVERIFY(!html.contains("<font"));
        QVERIFY(!html.contains("<div>"));
    }

    void formatting() {
        QVERIFY(Transcript::markdown("").isEmpty());
        QTextDocument doc;
        doc.setHtml(Transcript::markdown(R"(# 标题

正文 **粗体** 和 `<inline>`

- [x] 任务
- [ ] 下一个

```cpp
int main() {
    return a < b && c;
}
```

| Key | Value |
| --- | ----- |
| 文件 | file.cpp |
)"));
        const auto heading = doc.find("标题").charFormat().font();
        QVERIFY(heading.bold());
        QCOMPARE(heading.pixelSize(), 18);
        const auto body = doc.find("正文");
        QCOMPARE(body.blockFormat().lineHeight(), 140);
        QCOMPARE(body.charFormat().font().pixelSize(), 15);
        QCOMPARE(body.charFormat().font().family(), "Inter");
        QVERIFY(doc.find("粗体").charFormat().font().bold());
        const auto inlineCode = doc.find("<inline>").charFormat();
        QCOMPARE(inlineCode.font().family(), "JetBrains Mono");
        QCOMPARE(inlineCode.font().pixelSize(), 13);
        QCOMPARE(inlineCode.background().color(), QColor("#f4f4f5"));
        const auto task = doc.find("任务");
        QVERIFY(task.currentList());
        QCOMPARE(task.blockFormat().marker(), QTextBlockFormat::MarkerType::Checked);
        const auto line = doc.find("return");
        QCOMPARE(line.block().text(), "    return a < b && c;");
        QCOMPARE(line.charFormat().font().family(), "JetBrains Mono");
        QCOMPARE(line.charFormat().foreground().color(), QColor("#8050b0"));
        QCOMPARE(line.blockFormat().background().color(), QColor("#f4f4f5"));
        const auto table = doc.find("file.cpp").currentTable();
        QVERIFY(table);
        QCOMPARE(table->columns(), 2);
        QCOMPARE(table->rows(), 2);
    }

    void boundedMarkdown() {
        const auto sparse = QString("|x").repeated(300) + "|\n" + QString("|---").repeated(300)
                            + "|\n" + QString("|x|\n").repeated(500);
        const QStringList cases{
            QString(4000, '>') + " nested",
            QString("- ").repeated(4000) + "nested",
            QString("`x` ").repeated(10000),
            QString("- list\n").repeated(5000),
            QString(150000, 'x'),
            sparse
        };
        for (const auto &input : cases) {
            const auto source = input + "\n  <img src=x> &lt; 中文 🦊\n";
            const auto html = Transcript::markdown(source);
            QVERIFY(!html.contains("<img", Qt::CaseInsensitive));
            QVERIFY(html.size() < source.toHtmlEscaped().size() + 1024);
            QTextDocument doc;
            doc.setHtml(html);
            QCOMPARE(doc.toPlainText(), source);
        }
    }

    void denseCodeRemainsLiteral() {
        const QString line = QString("1,").repeated(80) + " // <img src=x> &amp; 中文";
        const auto code = (line + "\n").repeated(160) + "  return 1 < 2;";
        const auto html = Transcript::markdown("```cpp\n" + code + "\n```");
        QVERIFY(!html.contains("<img", Qt::CaseInsensitive));
        QVERIFY(html.size() < 300 * 1024);
        QTextDocument doc;
        doc.setHtml(html);
        QCOMPARE(doc.toPlainText(), code);
        QCOMPARE(doc.find("return").charFormat().font().family(), "JetBrains Mono");
        const auto diffLine = QString("1,").repeated(1700) + " // <x> &amp;";
        const auto highlighted = Review::highlight(diffLine, "numbers.cpp");
        QVERIFY(highlighted.size() < 8 * 1024);
        doc.setHtml(highlighted);
        QCOMPARE(doc.toPlainText(), diffLine);
    }

    void repeatedReferences() {
        const auto text = QString("[a][ref] ").repeated(500)
            + "\n\n[ref]: https://example.org/" + QString(9000, 'x');
        const auto html = Transcript::markdown(text);
        QVERIFY(html.size() < 512 * 1024);
        QTextDocument doc;
        doc.setHtml(html);
        QVERIFY(doc.toPlainText().count('a') >= 500);
    }

    void untrustedMarkdown() {
        const auto html = Transcript::markdown(
            "[web](https://example.com/test?q=one&b=two)\n"
            "[command](javascript:alert%281%29) [local](file:///tmp/private)\n"
            "[custom](relay://project) [data](data:text/html,x)\n"
            "![remote](https://example.com/tracker.png) ![disk](file:///tmp/asset.png)\n"
            "![](file:///tmp/empty.png)![](file:///tmp/empty.png)\n"
            "[![icon](https://example.com/icon.png)](file:///tmp/other)\n"
            "\n"
            "<img src=\"file:///tmp/private\"><script>raw()</script>\n"
            "\n"
            "```\"><img src=evil>\n"
            "<img src=evil>\n"
            "```");
        QVERIFY(!html.contains("<img", Qt::CaseInsensitive));
        QVERIFY(!html.contains("<script", Qt::CaseInsensitive));
        QVERIFY(!html.contains("tracker.png"));
        QVERIFY(!html.contains("asset.png"));
        QVERIFY(!html.contains("empty.png"));
        QVERIFY(!html.contains("icon.png"));
        QTextDocument doc;
        doc.setHtml(html);
        QCOMPARE(doc.find("web").charFormat().anchorHref(), "https://example.com/test?q=one&b=two");
        for (const auto &label : {"command", "local", "custom", "data", "remote", "disk", "icon"}) {
            const auto cursor = doc.find(label);
            QVERIFY2(!cursor.isNull(), label);
            QVERIFY2(cursor.charFormat().anchorHref().isEmpty(), label);
            QVERIFY(!cursor.charFormat().isImageFormat());
        }
        QVERIFY(doc.toPlainText().contains("<img src=evil>"));
    }
};

QTEST_MAIN(TranscriptTests)
#include "transcript_tests.moc"
