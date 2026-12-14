pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

Item {
    id: bar
    required property var shell
    readonly property var desk: shell.desk
    readonly property var current: shell.current
    readonly property bool wide: width >= 575
    implicitHeight: T.header + T.tabs

    function actions(anchor) {
        const items = [
            {key: "rename", label: qsTr("Rename workspace"), icon: "pencil"},
            {key: "pin", label: current.pinned ? qsTr("Unpin") : qsTr("Pin"), icon: current.pinned ? "pin-off" : "pin"},
            {key: "done", label: current.status === "done" ? qsTr("Reopen") : qsTr("Mark as done"), icon: "circle-check"}
        ]
        items.push({divider: true}, {key: "path", label: qsTr("Copy workspace path"), icon: "copy"})
        if (shell.hasGit)
            items.push({key: "worktree", label: qsTr("New Git worktree"), icon: "git-branch-plus"})
        items.push({divider: true}, {key: "archive", label: qsTr("Archive workspace"), icon: "archive"})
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
    function tabList(anchor) {
        const items = desk.tabs.map((tab, i) => ({
            key: tab.id, icon: T.agentIcon(tab.agent), label: qsTr("%1  ·  %2").arg(tab.agent).arg(i + 1),
            hint: tab.waiting ? qsTr("Needs approval") : tab.busy ? qsTr("Running") : tab.model || qsTr("Default model"),
            checked: shell.page === "chat" && tab.id === current.id
        }))
        items.push({divider: true}, {key: "history", label: qsTr("Open session history"), icon: "history"})
        shell.choices(anchor, items, key => {
            if (key === "history")
                shell.dialog("history")
            else
                desk.select(key)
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
            objectName: "workspaceActions"
            glyph: "ellipsis"
            tip: qsTr("Workspace options")
            implicitHeight: 25
            onClicked: bar.actions(this)
        }
        Item { Layout.fillWidth: true }
        ActionButton {
            objectName: "runCommand"
            enabled: bar.shell.canOpenCommand
            variant: "outline"
            glyph: bar.desk.command.busy ? "square-terminal" : "play"
            arrow: bar.wide
            iconSize: 13
            implicitWidth: arrow ? 49 : 34
            tip: qsTr("Open command panel")
            onClicked: bar.shell.page = "command"
        }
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
    component Tab: AbstractButton {
        id: tab
        required property string glyph
        required property bool active
        property bool closable: false
        property bool busy: false
        property bool waiting: false
        signal dismissed()
        implicitWidth: Math.min(224, Math.ceil(title.implicitWidth) + 42 + (closable ? 18 : 0) + (busy || waiting ? 16 : 0))
        implicitHeight: T.tabs - 5
        hoverEnabled: true
        Accessible.name: text
        padding: 0
        onActiveChanged: if (active) Qt.callLater(ensureVisible)
        Component.onCompleted: if (active) Qt.callLater(ensureVisible)
        function ensureVisible() {
            if (!active || !visible)
                return
            if (x < scroller.contentX)
                scroller.contentX = x
            if (x + width > scroller.contentX + scroller.width)
                scroller.contentX = x + width - scroller.width
        }
        background: Rectangle {
            radius: 7
            color: tab.active ? T.surface : tab.hovered || tab.visualFocus ? T.inset : "transparent"
        }
        contentItem: RowLayout {
            spacing: 6
            Glyph {
                Layout.leftMargin: 10
                name: tab.glyph
                color: tab.active ? T.ink : T.muted
                size: 14
            }
            LabelText {
                id: title
                text: tab.text
                elide: Text.ElideRight
                size: 13
                color: tab.active ? T.ink : T.muted
                Layout.fillWidth: true
            }
            Rectangle {
                visible: tab.busy || tab.waiting
                implicitWidth: 6; implicitHeight: 6; radius: 3
                color: tab.waiting ? T.amber : T.blue
            }
            ActionButton {
                visible: tab.closable
                opacity: tab.hovered || hovered || visualFocus ? 1 : 0
                implicitHeight: 18
                implicitWidth: 18
                Layout.rightMargin: 4
                iconSize: 12
                glyph: "x"
                tip: qsTr("Close tab")
                onClicked: tab.dismissed()
            }
        }
        HoverHandler { cursorShape: Qt.PointingHandCursor }
        TapHandler { acceptedButtons: Qt.MiddleButton; onTapped: if (tab.closable) tab.dismissed() }
    }
    RowLayout {
        y: T.header
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: 7
        anchors.rightMargin: 8
        height: T.tabs - 1
        spacing: 3
        Flickable {
            id: scroller
            Layout.fillWidth: true
            Layout.maximumWidth: tabs.implicitWidth
            Layout.preferredHeight: T.tabs - 5
            contentWidth: tabs.implicitWidth
            contentHeight: height
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            Row {
                id: tabs
                spacing: 3
                Repeater {
                    model: bar.desk.tabs
                    delegate: Tab {
                        required property var modelData
                        required property int index
                        objectName: "agent_" + modelData.id
                        glyph: T.agentIcon(modelData.agent)
                        text: {
                            const same = bar.desk.tabs.slice(0, index + 1).filter(t => t.agent === modelData.agent).length
                            return same > 1 ? qsTr("%1 %2").arg(modelData.agent).arg(same) : modelData.agent
                        }
                        active: bar.shell.page === "chat" && modelData.id === bar.current.id
                        busy: modelData.busy
                        waiting: modelData.waiting
                        closable: bar.desk.tabs.length > 1
                        onDismissed: bar.desk.closeTab(modelData.id)
                        onClicked: {
                            if (modelData.id !== bar.current.id)
                                bar.desk.select(modelData.id)
                            else
                                bar.shell.focusEditor()
                        }
                    }
                }
                Tab {
                    objectName: "commandTab"
                    glyph: "square-terminal"
                    active: bar.shell.page === "command"
                    busy: bar.desk.command.busy
                    text: bar.desk.command.commandLine || qsTr("Command")
                    onClicked: bar.shell.page = "command"
                }
                Tab {
                    visible: !!bar.shell.previewPath
                    glyph: bar.shell.previewMode === "file" ? "file-code" : "file-diff"
                    text: bar.shell.previewMode === "commit" ? bar.shell.previewPath.slice(0, 9) : T.basename(bar.shell.previewPath)
                    active: bar.shell.page === "preview"
                    closable: true
                    onClicked: bar.shell.page = "preview"
                    onDismissed: bar.shell.closePreview()
                }
            }
        }
        ActionButton {
            objectName: "newSession"
            glyph: "plus"
            implicitHeight: 26
            tip: qsTr("Add agent")
            onClicked: bar.shell.selectAgent(this)
        }
        Item { Layout.fillWidth: true; Layout.preferredWidth: 0 }
        ActionButton {
            glyph: "ellipsis"
            implicitHeight: 26
            tip: qsTr("All tabs")
            onClicked: bar.tabList(this)
        }
    }
    Rectangle { y: parent.height - 1; width: parent.width; height: 1; color: T.line }
}
