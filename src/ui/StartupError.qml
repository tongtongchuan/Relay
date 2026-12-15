import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "components"
import "themes"

Window {
    id: dialog
    required property string message
    title: qsTr("Relay could not start")
    flags: Qt.Dialog | Qt.WindowTitleHint | Qt.WindowCloseButtonHint
    modality: Qt.ApplicationModal
    width: Math.min(500, Screen.desktopAvailableWidth - 40)
    height: content.implicitHeight + 40
    visible: true

    Shortcut { sequence: "Escape"; onActivated: dialog.close() }
    ColumnLayout {
        id: content
        anchors.fill: parent
        anchors.margins: 20
        spacing: 16
        ScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(details.contentHeight, 280)
            contentWidth: availableWidth
            clip: true
            TextArea {
                id: details
                objectName: "startupError"
                text: dialog.message
                textFormat: TextEdit.PlainText
                wrapMode: TextEdit.Wrap
                readOnly: true
                selectByMouse: true
                color: T.ink
                padding: 0
                background: null
            }
        }
        ActionButton {
            objectName: "dismissStartupError"
            Layout.alignment: Qt.AlignRight
            text: qsTr("Close")
            variant: "primary"
            onClicked: dialog.close()
        }
    }
}
