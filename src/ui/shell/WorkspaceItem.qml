pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

AbstractButton {
    id: button
    required property var row
    required property bool selected
    readonly property bool subtitle: !row.pinned && (selected || !!row.directory || row.status === "review" || row.busy || row.waiting)
    readonly property color stateColor: row.waiting ? T.amber : row.busy ? T.blue : row.status === "review" ? T.green : T.muted
    objectName: "workspace_" + row.workspace
    implicitHeight: subtitle ? 52 : row.pinned ? 35 : 37
    hoverEnabled: true
    Accessible.name: row.title
    padding: 0
    topInset: 1
    bottomInset: 1
    background: Rectangle {
        radius: 9
        color: button.selected ? "#fdfdfd" : button.hovered || button.visualFocus ? T.hover : "transparent"
    }
    contentItem: Item {
        RowLayout {
            anchors.top: parent.top
            anchors.topMargin: button.subtitle ? 8 : Math.round((parent.height - 19) / 2)
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: button.row.pinned ? 9 : 21
            anchors.rightMargin: 10
            height: 19
            spacing: 8
            ProjectIcon {
                project: button.row.name
                busy: !!button.row.busy
                waiting: !!button.row.waiting
            }
            LabelText {
                Layout.fillWidth: true
                size: 14
                text: button.row.title
                elide: Text.ElideRight
            }
            LabelText { color: T.muted; size: 11; text: button.row.updated }
        }
        RowLayout {
            visible: button.subtitle
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: 47
            anchors.rightMargin: 10
            anchors.bottom: parent.bottom
            anchors.bottomMargin: 7
            height: 16
            spacing: 4
            Glyph {
                size: 12
                name: button.row.directory ? "git-branch" : "folder"
                color: button.row.directory ? T.purple : T.muted
            }
            LabelText {
                Layout.maximumWidth: parent.width * 0.6
                text: button.row.directory ? T.basename(button.row.directory) : button.row.name
                color: button.row.directory ? T.purple : T.muted
                size: 11
                elide: Text.ElideRight
            }
            LabelText { text: " · "; color: T.soft; size: 11 }
            Glyph {
                size: 12
                name: button.row.busy ? "circle-dot" : button.row.status === "review" ? "circle-check" : T.agentIcon(button.row.agent)
                color: button.stateColor
            }
            LabelText {
                size: 11
                text: button.row.count > 1 ? qsTr("%1 agents").arg(button.row.count) : button.row.agent
                color: button.stateColor
                Layout.fillWidth: true
                elide: Text.ElideRight
            }
        }
    }
    ToolTip.visible: hovered
    ToolTip.delay: 900
    ToolTip.text: row.title + "\n" + row.path
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
