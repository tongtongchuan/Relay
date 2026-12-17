pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Button {
    id: control

    required property var connection
    required property color indicatorColor
    required property string statusText
    signal dismissed

    height: 36
    horizontalPadding: 12
    text: "Codex"
    Accessible.description: qsTr("%1. View connection details and choose an executable.").arg(statusText)
    onClicked: details.open()

    background: Rectangle {
        radius: 8
        color: control.hovered || control.down ? control.palette.mid : "transparent"
        border.color: control.visualFocus ? control.palette.highlight : "transparent"
    }

    contentItem: RowLayout {
        spacing: 10

        Rectangle {
            objectName: "connectionIndicator"
            implicitWidth: 8
            implicitHeight: 8
            radius: 4
            color: control.indicatorColor
        }

        Label {
            Layout.fillWidth: true
            text: control.text
            color: control.palette.windowText
            font.pixelSize: 14
            font.weight: Font.Medium
        }
    }

    component Detail: RowLayout {
        id: row

        required property string label
        required property string value

        spacing: 14
        Layout.fillWidth: true

        Label {
            Layout.alignment: Qt.AlignTop
            Layout.preferredWidth: 92
            text: row.label
            color: control.palette.placeholderText
            font.pixelSize: 13
        }

        TextEdit {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: row.value || "—"
            textFormat: TextEdit.PlainText
            readOnly: true
            selectByMouse: true
            wrapMode: TextEdit.Wrap
            color: control.palette.windowText
            font.pixelSize: 13
        }
    }

    component ActionButton: Button {
        id: action

        property bool primary: false
        horizontalPadding: 12
        verticalPadding: 8
        font.pixelSize: 13
        opacity: enabled ? 1 : 0.5
        palette.buttonText: primary ? control.palette.highlightedText : control.palette.windowText
        background: Rectangle {
            radius: 8
            color: action.primary ? control.palette.highlight : control.palette.alternateBase
            opacity: action.hovered ? 0.8 : 1
            border.color: action.visualFocus ? control.palette.windowText : "transparent"
        }
    }

    Popup {
        id: details
        objectName: "connectionDetails"
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(492, parent.width - 32)
        height: Math.min(implicitHeight, parent.height - 28)
        padding: 22
        modal: true
        focus: true
        onClosed: control.dismissed()

        background: Rectangle {
            color: control.palette.window
            radius: 16
            border.color: control.palette.mid
        }

        contentItem: ColumnLayout {
            spacing: 18

            Label {
                text: qsTr("Codex connection")
                color: control.palette.windowText
                font.pixelSize: 19
                font.weight: Font.DemiBold
            }

            ScrollView {
                id: scroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumHeight: 0
                contentWidth: availableWidth
                clip: true

                ColumnLayout {
                    width: scroll.availableWidth - 12
                    spacing: 12

                    Detail {
                        objectName: "connectionStatus"
                        label: qsTr("Status")
                        value: control.statusText
                    }

                    Detail {
                        label: qsTr("Account")
                        value: control.connection.account
                    }

                    Detail {
                        objectName: "connectionProvider"
                        label: qsTr("Provider")
                        value: control.connection.modelProvider
                        visible: value.length > 0
                    }

                    Detail {
                        objectName: "connectionModel"
                        label: qsTr("Model")
                        value: control.connection.modelName
                        visible: value.length > 0
                    }

                    Detail {
                        objectName: "connectionVersion"
                        label: qsTr("Version")
                        value: control.connection.version
                    }

                    Detail {
                        label: qsTr("Executable")
                        value: control.connection.executable
                    }

                    Detail {
                        objectName: "connectionHome"
                        label: "CODEX_HOME"
                        value: control.connection.codexHome
                    }

                    Detail {
                        objectName: "connectionFolder"
                        label: qsTr("Folder")
                        value: control.connection.workingDirectory
                        visible: value.length > 0
                    }

                    Label {
                        objectName: "connectionIssue"
                        Layout.fillWidth: true
                        visible: text.length > 0
                        text: control.connection.connectionIssue
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        color: control.palette.windowText
                        font.pixelSize: 13
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                ActionButton {
                    objectName: "chooseExecutable"
                    text: qsTr("Choose file…")
                    onClicked: control.connection.chooseExecutable()
                }

                ActionButton {
                    objectName: "useAutomatic"
                    text: qsTr("Use auto")
                    visible: !control.connection.automatic
                    onClicked: control.connection.useAutomatic()
                }

                Item {
                    Layout.fillWidth: true
                }

                ActionButton {
                    objectName: "retryConnection"
                    text: control.connection.connected ? qsTr("Reconnect") : qsTr("Retry")
                    enabled: !control.connection.connecting
                    onClicked: control.connection.retry()
                }

                ActionButton {
                    objectName: "closeConnection"
                    text: qsTr("Done")
                    primary: true
                    onClicked: details.close()
                }
            }
        }
    }
}
