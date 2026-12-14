#include <QFile>
#include <QProcess>
#include <QRegularExpression>
#include <QTemporaryDir>
#include <QTest>
#include <QTranslator>
#include <QXmlStreamReader>

class TranslationTests final : public QObject {
    Q_OBJECT

    static QStringList placeholders(const QString &text) {
        static const QRegularExpression variable(R"(%L?([1-9]\d?|n))");
        QStringList result;
        auto matches = variable.globalMatch(text);
        while (matches.hasNext())
            result.append(matches.next().captured());
        result.sort();
        return result;
    }

private slots:
    void allLabelsResolve() {
        // Ask Linguist to scan the actual sources. This catches new tr() and qsTr()
        // calls even if someone forgot to update or release the translation file.
        QTemporaryDir dir;
        QVERIFY(dir.isValid());
        const auto extracted = dir.filePath("extracted.ts");
        const auto root = qEnvironmentVariable("RELAY_SOURCE");
        QProcess lupdate;
        lupdate.setWorkingDirectory(root);
        lupdate.start(qEnvironmentVariable("RELAY_LUPDATE"),
                      {"src", "-locations", "none", "-source-language", "zh_CN",
                       "-target-language", "en", "-no-obsolete", "-ts", extracted});
        QVERIFY2(lupdate.waitForFinished(), qPrintable(lupdate.errorString()));
        QVERIFY2(lupdate.exitCode() == 0, lupdate.readAllStandardError().constData());

        QTranslator english;
        QVERIFY(english.load(":/i18n/relay_en.qm"));
        QFile file(extracted);
        QVERIFY(file.open(QFile::ReadOnly));
        QXmlStreamReader xml(&file);
        QByteArray context;
        int count = 0;
        while (!xml.atEnd()) {
            if (xml.readNext() != QXmlStreamReader::StartElement)
                continue;
            if (xml.name() == u"name")
                context = xml.readElementText().toUtf8();
            if (xml.name() != u"source")
                continue;
            const auto source = xml.readElementText();
            const auto label = english.translate(context.constData(), source.toUtf8().constData());
            QVERIFY2(!label.trimmed().isEmpty(), qPrintable(context + " / " + source));
            QCOMPARE(placeholders(label), placeholders(source));
            ++count;
        }
        QVERIFY2(!xml.hasError(), qPrintable(xml.errorString()));
        QVERIFY(count > 0);
        qInfo() << count << "translated strings checked";
    }
};

QTEST_GUILESS_MAIN(TranslationTests)
#include "translations.moc"
