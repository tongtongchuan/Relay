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
    required property string status
    required property int added
    required property int removed
    required property bool staged
    required property bool unstaged
    required property bool binary
    readonly property bool changes: panel.view === "changes"
    readonly property bool canStage: changes && !folder && panel.gitChanges && status !== "" && status !== "U"
    readonly property bool selected: panel.shell.page === "preview" && path === panel.shell.previewPath
                                     && panel.shell.previewMode === panel.previewMode
    readonly property bool unstage: staged && (!unstaged || panel.mode === "staged")
    readonly property string actionLabel: unstage ? qsTr("Unstage file") : qsTr("Stage file")
    readonly property color stateColor: status === "D" || status === "U" ? T.red : staged || status === "?" || status === "A" ? T.green : T.amber
    objectName: (folder ? "directory_" : "file_") + path
    implicitHeight: 30
    padding: 0
    hoverEnabled: true
    Accessible.name: path
    onClicked: panel.open(index, path, folder)
    ToolTip.visible: hovered && !stage.hovered && !reference.hovered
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
            visible: !row.folder && !row.changes && (row.hovered || hovered || visualFocus)
            implicitHeight: 22
            glyph: "at-sign"
            iconSize: 13
            tip: qsTr("Reference in message")
            onClicked: row.panel.shell.attach(row.path)
        }
        Row {
            visible: row.changes && !row.binary && row.panel.mode !== "staged" && row.panel.mode !== "unstaged"
            Layout.rightMargin: row.folder ? 23 : 1
            spacing: 5
            LabelText { color: T.green; size: 12; text: "+" + T.compactNumber(row.added) }
            LabelText { color: T.red; size: 12; text: "−" + T.compactNumber(row.removed) }
        }
        AbstractButton {
            id: stage
            visible: !row.folder && !!row.status
            enabled: row.canStage && !row.panel.repo.busy
            objectName: "stage_" + row.path
            implicitWidth: 20
            implicitHeight: 25
            Layout.rightMargin: 3
            hoverEnabled: true
            Accessible.name: row.actionLabel + " " + row.name
            ToolTip.visible: hovered && enabled
            ToolTip.text: row.actionLabel
            ToolTip.delay: 300
            onClicked: row.panel.repo.setStaged(row.path, !row.unstage)
            leftInset: 2
            rightInset: 2
            topInset: 4
            bottomInset: 4
            background: Rectangle {
                radius: 4
                color: stage.hovered && stage.enabled ? "white" : "transparent"
                border.color: Qt.alpha(row.stateColor, 0.45)
            }
            contentItem: Item {
                Glyph {
                    size: 11
                    name: stage.hovered && stage.enabled ? row.unstage ? "x" : "plus"
                         : row.status === "U" ? "circle-alert" : row.status === "D" ? "file-minus"
                         : row.unstage ? "check" : ["?", "A"].includes(row.status) ? "plus"
                         : row.staged ? "check-check" : row.status === "R" ? "arrow-right" : "dot"
                    color: row.stateColor
                    anchors.centerIn: parent
                }
            }
            HoverHandler { cursorShape: Qt.PointingHandCursor }
        }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
