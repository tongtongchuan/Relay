pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../components"
import "../themes"

Item {
    id: bar
    required property var shell
    readonly property var desk: shell.desk
    readonly property var current: shell.current
    readonly property bool wide: width >= 575
    implicitHeight: T.header

    function actions(anchor) {
        const items = [
            {key: "rename", label: qsTr("Rename session"), icon: "pencil"},
            {key: "pin", label: current.pinned ? qsTr("Unpin") : qsTr("Pin"), icon: current.pinned ? "pin-off" : "pin"},
            {key: "done", label: current.status === "done" ? qsTr("Reopen") : qsTr("Mark as done"), icon: "circle-check"}
        ]
        items.push({divider: true}, {key: "path", label: qsTr("Copy workspace path"), icon: "copy"})
        if (shell.hasGit)
            items.push({key: "worktree", label: qsTr("New Git worktree"), icon: "git-branch-plus"})
        items.push({divider: true}, {key: "archive", label: qsTr("Archive session"), icon: "archive"})
        shell.choices(anchor, items, key => {
            if (key === "pin")
                desk.pin(!current.pinned)
            else if (key === "done")
                desk.markDone(current.status !== "done")
            else if (key === "path")
                desk.copy(current.path)
            else if (key === "archive")
                desk.archive()
            else
                shell.dialog(key)
        })
    }
    RowLayout {
        height: T.header
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: bar.shell.sideOpen ? 17 : 9
        anchors.rightMargin: 12
        spacing: 7
        ActionButton {
            visible: !bar.shell.sideOpen
            glyph: "panel-left"
            tip: qsTr("Show sidebar")
            onClicked: bar.shell.toggleSide()
        }
        LabelText {
            text: bar.current.title
            size: 14
            strong: true
            Layout.preferredWidth: Math.min(implicitWidth, bar.width * 0.36)
            Layout.minimumWidth: 42
            elide: Text.ElideRight
            TapHandler { onDoubleTapped: bar.shell.dialog("rename") }
        }
        LabelText {
            visible: bar.wide
            text: bar.current.name
            size: 13
            elide: Text.ElideRight
            Layout.maximumWidth: Math.min(150, bar.width * 0.16)
            Layout.leftMargin: 3
            color: T.muted
        }
        ActionButton {
            objectName: "sessionActions"
            glyph: "ellipsis"
            tip: qsTr("Session options")
            implicitHeight: 25
            onClicked: bar.actions(this)
        }
        Item { Layout.fillWidth: true }
        ActionButton {
            variant: "outline"
            glyph: "folder-open"
            tip: qsTr("Open workspace folder")
            implicitWidth: 35
            iconColor: T.muted
            onClicked: bar.desk.showFolder()
        }
        ActionButton {
            objectName: "commit"
            visible: bar.shell.hasGit
            variant: "outline"
            glyph: "git-commit-horizontal"
            text: bar.wide ? qsTr("Commit") : ""
            iconColor: T.muted
            tip: qsTr("Commit staged changes")
            enabled: !bar.shell.repo.busy
            onClicked: bar.shell.dialog("commit")
        }
        ActionButton {
            visible: !bar.shell.reviewOpen
            objectName: "toggleReview"
            glyph: "panel-right"
            tip: qsTr("Show files and changes")
            onClicked: bar.shell.toggleReview()
        }
    }
    Rectangle { y: T.header - 1; width: parent.width; height: 1; color: T.line }
}
