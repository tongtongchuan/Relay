pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

AbstractButton {
    id: summary
    required property var shell
    readonly property var desk: shell.desk
    readonly property var files: desk.changes
    readonly property bool compact: width < 480
    readonly property string title: qsTr("Latest changes from %1").arg(shell.current.agent || "")
    readonly property string count: files.length === 1 ? qsTr("1 file") : qsTr("%1 files").arg(files.length)
    objectName: "viewChanges"
    visible: files.length > 0 && !desk.parsing
    implicitHeight: 40
    horizontalPadding: 12
    hoverEnabled: true
    Accessible.name: qsTr("View changes") + " · " + title + " · " + count
    ToolTip.visible: hovered
    ToolTip.delay: 650
    ToolTip.text: desk.changesLimited ? qsTr("Only the first 30,000 changed files in this session are shown.")
                                     : qsTr("View the latest changes reported by this agent")
    onClicked: if (files.length) shell.openChange(files[0].path)
    background: Rectangle {
        radius: 10
        color: summary.hovered ? T.surface : "white"
        border.color: summary.visualFocus ? T.focus : T.line
    }
    contentItem: RowLayout {
        spacing: 8
        Glyph { name: "file-diff"; color: T.muted; size: 15 }
        LabelText {
            text: summary.compact ? qsTr("View changes") : summary.title
            strong: true
            elide: Text.ElideRight
            Layout.minimumWidth: 0
            Layout.preferredWidth: implicitWidth
            size: 13
        }
        LabelText { text: summary.count; color: T.muted; size: 12 }
        LabelText {
            text: "+" + T.compactNumber(summary.files.reduce((sum, file) => sum + file.added, 0))
            color: T.green
            size: 12
        }
        LabelText {
            text: "−" + T.compactNumber(summary.files.reduce((sum, file) => sum + file.removed, 0))
            color: T.red
            size: 12
        }
        Item { Layout.fillWidth: true }
        LabelText { visible: !summary.compact; text: qsTr("View changes"); color: T.muted; size: 12 }
        Glyph { name: "chevron-right"; color: T.muted; size: 13 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
