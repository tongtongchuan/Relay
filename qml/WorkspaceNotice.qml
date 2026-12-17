import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Pane {
    id: notice

    required property var connection
    required property color accent
    signal dismissed

    readonly property bool hasApprovalNotice: connection.approvalText.length > 0
    visible: hasApprovalNotice || connection.workspaceIssue.length > 0
    padding: 10
    horizontalPadding: 14

    background: Rectangle {
        radius: 10
        color: Qt.alpha(notice.accent, 0.09)
        border.color: Qt.alpha(notice.accent, 0.35)
    }

    contentItem: ColumnLayout {
        spacing: 6

        Label {
            objectName: "threadError"
            Layout.fillWidth: true
            visible: text.length > 0
            text: notice.connection.workspaceIssue
            textFormat: Text.PlainText
            color: notice.palette.windowText
            font.pixelSize: 13
            wrapMode: Text.Wrap
        }

        RowLayout {
            visible: notice.hasApprovalNotice
            Layout.fillWidth: true

            Label {
                objectName: "approvalNotice"
                Layout.fillWidth: true
                text: notice.connection.approvalText
                textFormat: Text.PlainText
                color: notice.palette.windowText
                font.pixelSize: 13
                wrapMode: Text.Wrap
            }

            ToolButton {
                id: dismiss

                objectName: "dismissApproval"
                text: qsTr("Dismiss")
                font.pixelSize: 13
                palette.buttonText: notice.palette.windowText
                background: Rectangle {
                    implicitHeight: 30
                    color: dismiss.hovered || dismiss.down ? dismiss.palette.mid : "transparent"
                    border.color: dismiss.visualFocus ? dismiss.palette.highlight : "transparent"
                    radius: 6
                }
                onPressed: notice.connection.pressDismiss()
                onCanceled: notice.connection.cancelDismiss()
                onClicked: {
                    if (notice.connection.dismissApprovalNotice())
                        notice.dismissed();
                }
            }
        }
    }
}
