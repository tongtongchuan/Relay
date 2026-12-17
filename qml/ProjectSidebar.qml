import QtQuick
import QtQuick.Controls.Basic

Pane {
    id: sidebar

    required property var connection
    required property var connectionStatus
    required property Action newProjectAction
    signal connectionDismissed

    padding: 0
    background: Rectangle {
        color: sidebar.palette.alternateBase

        Rectangle {
            anchors.right: parent.right
            width: 1
            height: parent.height
            color: sidebar.palette.mid
        }
    }

    Row {
        x: 18
        height: 58
        spacing: 7

        Image {
            anchors.verticalCenter: parent.verticalCenter
            source: "icons/relay.svg"
            width: 26
            height: 26
            sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
        }

        Label {
            anchors.verticalCenter: parent.verticalCenter
            text: "Relay"
            color: sidebar.palette.windowText
            font.pixelSize: 17
            font.weight: Font.DemiBold
        }
    }

    Column {
        x: 22
        y: 76
        width: parent.width - x - 12
        spacing: 8

        Item {
            width: parent.width
            height: addButton.height

            Label {
                objectName: "projectsHeading"
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Projects")
                color: sidebar.palette.windowText
                font.pixelSize: 13
                font.weight: Font.DemiBold
            }

            SidebarToolButton {
                id: addButton
                objectName: "newProject"
                anchors.right: parent.right
                action: sidebar.newProjectAction
                icon.source: "icons/plus.svg"
                ToolTip.text: text + " (" + action.shortcut + ")"
            }
        }

        Row {
            spacing: 9

            Image {
                anchors.verticalCenter: parent.verticalCenter
                source: "icons/folder.svg"
                width: 17
                height: 17
            }

            Label {
                objectName: "currentProject"
                width: sidebar.width - 70
                text: sidebar.connection.projectName || qsTr("No projects yet")
                textFormat: Text.PlainText
                maximumLineCount: 1
                elide: Text.ElideRight
                color: sidebar.connection.projectName ? sidebar.palette.windowText : sidebar.palette.placeholderText
                font.pixelSize: 13
            }
        }
    }

    ConnectionButton {
        objectName: "connectionButton"
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: 10
        connection: sidebar.connection
        statusText: sidebar.connectionStatus.label
        indicatorColor: sidebar.connectionStatus.indicator
        onDismissed: sidebar.connectionDismissed()
    }
}
