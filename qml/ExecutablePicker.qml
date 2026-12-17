import QtQuick.Dialogs

FileDialog {
    title: qsTr("Choose the Codex executable")
    fileMode: FileDialog.OpenFile
    options: FileDialog.DontResolveSymlinks
}
