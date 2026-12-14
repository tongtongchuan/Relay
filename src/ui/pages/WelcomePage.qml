pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../components"
import "../themes"

Item {
    id: welcome
    required property var shell

    ColumnLayout {
        anchors.centerIn: parent
        spacing: 12
        Image {
            Layout.alignment: Qt.AlignHCenter
            Layout.preferredWidth: 56
            Layout.preferredHeight: 56
            source: "qrc:/assets/relay.svg"
            sourceSize: Qt.size(112, 112)
        }
        LabelText {
            Layout.alignment: Qt.AlignHCenter
            text: "Relay"
            size: 26
            strong: true
        }
        LabelText {
            Layout.alignment: Qt.AlignHCenter
            text: qsTr("Open a local folder to work with Codex, Pi, or an ACP agent.")
            color: T.muted
        }
        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 12
            spacing: 10
            ActionButton {
                objectName: "openProject"
                glyph: "folder-open"
                text: qsTr("Open project")
                tip: T.ctrl + "+O"
                variant: "primary"
                implicitHeight: 36
                onClicked: welcome.shell.openFolder()
            }
            ActionButton {
                objectName: "settings"
                glyph: "settings"
                text: qsTr("Settings")
                tip: T.ctrl + "+,"
                variant: "outline"
                implicitHeight: 36
                onClicked: welcome.shell.settings()
            }
        }
    }
}
