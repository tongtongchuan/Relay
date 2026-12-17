import QtQuick.Dialogs

FolderDialog {
    title: qsTr("Select a folder for the new project")
    acceptLabel: qsTr("Open project")

    // The Qt Quick fallback can leave focus on its hidden popup window.
    onVisibleChanged: {
        if (!visible && parentWindow && parentWindow.active)
            parentWindow.requestActivate();
    }
}
