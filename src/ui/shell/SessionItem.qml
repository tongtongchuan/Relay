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
    readonly property var status: {
        if (row.waiting)
            return {text: qsTr("Needs approval"), icon: "circle-alert", color: T.amber}
        if (row.busy)
            return {text: qsTr("Running"), icon: "circle-dot", color: T.blue}
        if (row.status === "review")
            return {text: qsTr("Ready to review"), icon: "circle-check", color: T.green}
        if (row.status === "done")
            return {text: qsTr("Done"), icon: "circle-check", color: T.muted}
        return null
    }
    objectName: "session_" + row.id
    implicitHeight: 35
    hoverEnabled: true
    Accessible.name: [row.title, row.agent, status?.text].filter(Boolean).join(" · ")
    padding: 0
    topInset: 1
    bottomInset: 1
    background: Rectangle {
        radius: 8
        color: button.selected ? "white" : button.hovered || button.visualFocus ? T.hover : "transparent"
        border.width: button.visualFocus ? 1 : 0
        border.color: T.focus
    }
    contentItem: RowLayout {
        spacing: 7
        Glyph {
            Layout.leftMargin: 39
            name: T.agentIcon(button.row.agent)
            size: 14
            color: button.selected ? T.ink : T.muted
        }
        LabelText {
            Layout.fillWidth: true
            size: 13
            text: button.row.title
            color: button.row.status === "done" && !button.selected ? T.muted : T.ink
            elide: Text.ElideRight
        }
        Glyph { visible: !!button.row.pinned; name: "pin"; size: 12 }
        Glyph {
            visible: !!button.status
            name: button.status?.icon ?? ""
            color: button.status?.color ?? T.muted
            size: 13
        }
        LabelText {
            Layout.rightMargin: 8
            color: T.muted
            size: 11
            text: button.row.updated
        }
    }
    ToolTip.visible: hovered
    ToolTip.delay: 650
    ToolTip.text: Accessible.name
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
