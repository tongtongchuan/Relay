import QtQuick
import QtQuick.Controls.Basic

ApplicationWindow {
    id: root

    required property var connection

    width: Math.min(1100, Screen.desktopAvailableWidth)
    height: Math.min(720, Screen.desktopAvailableHeight)
    minimumWidth: 520
    minimumHeight: 360
    visible: true
    title: "Relay"

    property bool dark: Application.styleHints.colorScheme === Qt.Dark
    palette: RelayPalette {
        id: theme
        darkMode: root.dark
    }

    readonly property var connectionStatus: {
        if (connection.connected)
            return {
                label: qsTr("Connected"),
                indicator: theme.online
            };
        if (connection.connecting)
            return {
                label: qsTr("Connecting…"),
                indicator: theme.connecting
            };
        return {
            label: qsTr("Offline"),
            indicator: theme.offline
        };
    }

    readonly property bool compact: width < 760
    property bool wideSidebarOpen: true
    property bool compactSidebarOpen: false

    function toggleSidebar(): void {
        if (compact)
            compactSidebarOpen = !compactSidebarOpen;
        else
            wideSidebarOpen = !wideSidebarOpen;
        composer.focusEditor();
    }

    Shortcut {
        id: sidebarShortcut
        sequence: "Ctrl+B"
        onActivated: root.toggleSidebar()
    }

    Action {
        id: newProject
        text: qsTr("New project")
        shortcut: "Ctrl+O"
        enabled: root.connection.canOpenProject
        onTriggered: {
            composer.focusEditor();
            root.connection.chooseFolder();
        }
    }

    ProjectSidebar {
        id: sidebar
        objectName: "projectSidebar"
        width: root.compact ? 184 : 232
        height: parent.height
        connection: root.connection
        connectionStatus: root.connectionStatus
        newProjectAction: newProject
        visible: root.compact ? root.compactSidebarOpen : root.wideSidebarOpen
        onConnectionDismissed: composer.focusEditor()
    }

    SidebarToolButton {
        objectName: "toggleSidebar"
        x: sidebar.visible ? sidebar.width - width - 12 : 14
        y: 12
        text: sidebar.visible ? qsTr("Hide projects") : qsTr("Show projects")
        icon.source: "icons/sidebar.svg"
        ToolTip.text: text + " (" + sidebarShortcut.nativeText + ")"
        onClicked: root.toggleSidebar()
    }

    Item {
        id: workspace
        anchors.fill: parent
        anchors.leftMargin: sidebar.visible ? sidebar.width : 0

        Column {
            objectName: "projectHeader"
            visible: root.connection.startingThread || root.connection.workingDirectory.length > 0
            x: sidebar.visible ? 24 : 58
            y: (58 - height) / 2
            width: parent.width - x - 20
            spacing: 1

            Label {
                width: parent.width
                text: root.connection.startingThread ? qsTr("Starting chat…") : root.connection.projectName
                textFormat: Text.PlainText
                maximumLineCount: 1
                elide: Text.ElideRight
                color: root.palette.windowText
                font.pixelSize: 14
                font.weight: Font.DemiBold
            }

            Label {
                objectName: "workingDirectory"
                width: parent.width
                visible: text.length > 0
                text: root.connection.workingDirectory
                textFormat: Text.PlainText
                maximumLineCount: 1
                elide: Text.ElideMiddle
                color: root.palette.placeholderText
                font.pixelSize: 12
            }
        }

        Timeline {
            id: timeline
            objectName: "timeline"
            model: root.connection.messages
            messageWidth: content.width
            y: 58
            width: parent.width
            height: Math.max(0, content.y - y - 8)
            visible: count > 0
        }

        Column {
            id: content

            readonly property real room: workspace.height - 84 - (notice.visible ? notice.height + spacing : 0)
            readonly property real reservedHeight: timeline.visible ? 160 : heading.visible ? heading.height + spacing : 0

            width: Math.min(676, parent.width - (root.compact ? 32 : 80))
            anchors.horizontalCenter: parent.horizontalCenter
            y: timeline.visible ? parent.height - height - (root.height < 500 ? 10 : 24) : (parent.height - height) / 2 + 22
            spacing: timeline.visible ? 8 : root.height < 500 ? 16 : 28

            Column {
                id: heading
                width: parent.width
                visible: !timeline.visible && content.room >= 240
                spacing: 12

                Image {
                    visible: content.room >= 410
                    anchors.horizontalCenter: parent.horizontalCenter
                    source: "icons/relay.svg"
                    width: 54
                    height: 54
                    sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
                }

                Label {
                    width: parent.width
                    text: qsTr("What are we working on?")
                    color: root.palette.windowText
                    font.pixelSize: workspace.width < 480 ? 21 : 28
                    font.weight: Font.DemiBold
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                }
            }

            WorkspaceNotice {
                id: notice
                width: parent.width
                connection: root.connection
                accent: root.connection.noticeError ? theme.offline : theme.connecting
                onDismissed: composer.focusEditor()
            }

            Composer {
                id: composer
                objectName: "composer"
                width: parent.width
                focus: true
                connection: root.connection
                statusText: root.connection.composerStatus
                editorHeightLimit: Math.max(32, Math.min(140, content.room - 84 - content.reservedHeight))
            }
        }
    }
}
