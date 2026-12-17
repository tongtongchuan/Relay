#include <QDir>
#include <QFile>
#include <QTemporaryDir>
#include <QtQuickTest/quicktest.h>

int main(int argc, char **argv)
{
    QTemporaryDir root;
    if (!root.isValid() || !QDir(root.path()).mkdir(QStringLiteral("中文 项目")))
        qFatal("Could not create the picker test folder");

    // Limit StandardPaths.TempLocation to this test's own directory.
#ifdef Q_OS_WIN
    constexpr auto tempVariable = "TMP";
#else
    constexpr auto tempVariable = "TMPDIR";
#endif
    if (!qputenv(tempVariable, QFile::encodeName(root.path())))
        qFatal("Could not set the picker test directory");
    return quick_test_main(argc, argv, "window", nullptr);
}
