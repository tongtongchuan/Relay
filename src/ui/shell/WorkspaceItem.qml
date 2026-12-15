pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

RowLayout {
    id: folder
    required property var row
    required property string label
    required property bool collapsed
    required property bool filtering
    required property bool selected
    signal toggle()
    signal create(var anchor)
    spacing: 2
    implicitHeight: 37
    AbstractButton {
        id: fold
        objectName: "workspace_" + folder.row.id
        Layout.fillWidth: true
        implicitHeight: 32
        padding: 0
        hoverEnabled: true
        Accessible.name: folder.row.path
        enabled: !folder.filtering
        onClicked: folder.toggle()
        background: Rectangle {
            radius: 7
            color: fold.hovered || fold.visualFocus ? T.hover : "transparent"
        }
        contentItem: RowLayout {
            spacing: 6
            Glyph {
                Layout.leftMargin: 5
                name: folder.collapsed ? "chevron-right" : "chevron-down"
                size: 12
                opacity: folder.filtering ? 0 : 1
            }
            Glyph {
                name: folder.collapsed ? "folder" : "folder-open"
                color: folder.selected ? T.ink : T.muted
                size: 16
            }
            LabelText {
                Layout.fillWidth: true
                text: folder.label
                size: 13
                strong: folder.selected
                color: folder.selected ? T.ink : T.body
                elide: Text.ElideLeft
            }
            Rectangle {
                visible: folder.collapsed && folder.row.busy
                Layout.rightMargin: 6
                implicitWidth: 7
                implicitHeight: 7
                radius: 4
                color: folder.row.waiting ? T.amber : T.blue
            }
        }
        ToolTip.visible: hovered
        ToolTip.delay: 650
        ToolTip.text: folder.row.path
        HoverHandler { cursorShape: Qt.PointingHandCursor }
    }
    ActionButton {
        objectName: "newSession_" + folder.row.id
        implicitHeight: 26
        glyph: "plus"
        tip: qsTr("New session in %1").arg(folder.label)
        onClicked: folder.create(this)
    }
}
