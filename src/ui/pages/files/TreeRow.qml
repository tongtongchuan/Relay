pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

AbstractButton {
    id: row
    required property var panel
    required property int index
    required property string name
    required property string path
    required property int depth
    required property bool folder
    required property bool expanded
    readonly property bool selected: panel.shell.page === "preview" && !panel.shell.sessionDiff.path
                                     && path === panel.shell.previewPath
    objectName: (folder ? "directory_" : "file_") + path
    implicitHeight: 30
    padding: 0
    hoverEnabled: true
    Accessible.name: path
    onClicked: panel.open(index, path, folder)
    ToolTip.visible: hovered && !reference.hovered
    ToolTip.delay: 800
    ToolTip.text: path
    background: Rectangle {
        radius: 6
        color: row.selected ? "white" : row.hovered || row.visualFocus ? T.hover : "transparent"
    }
    contentItem: RowLayout {
        spacing: 6
        Item { Layout.preferredWidth: Math.min(3 + row.depth * 14, row.width * 0.30) }
        Glyph {
            visible: row.folder
            name: row.expanded ? "chevron-down" : "chevron-right"
            size: 13
        }
        FileBadge {
            visible: !row.folder
            filename: row.name
            Layout.leftMargin: 3
        }
        LabelText {
            Layout.fillWidth: true
            size: 13
            text: row.name
            elide: row.folder ? Text.ElideRight : Text.ElideMiddle
        }
        ActionButton {
            id: reference
            visible: !row.folder && (row.hovered || hovered || visualFocus)
            implicitHeight: 22
            glyph: "at-sign"
            iconSize: 13
            tip: qsTr("Reference in message")
            onClicked: row.panel.shell.attach(row.path)
        }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
