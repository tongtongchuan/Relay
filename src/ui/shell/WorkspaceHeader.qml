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
            {key: "rename", label: qsTr("重命名工作区"), icon: "pencil"},
            {key: "pin", label: current.pinned ? qsTr("取消置顶") : qsTr("置顶"), icon: current.pinned ? "pin-off" : "pin"},
            {key: "done", label: current.status === "done" ? qsTr("重新打开") : qsTr("标记为已完成"), icon: "circle-check"}
        ]
        if (!shell.demo) {
            items.push({divider: true}, {key: "path", label: qsTr("复制工作区路径"), icon: "copy"})
            if (shell.hasGit)
                items.push({key: "worktree", label: qsTr("新建 Git 工作树"), icon: "git-branch-plus"})
        }
        items.push({divider: true}, {key: "archive", label: qsTr("归档工作区"), icon: "archive"})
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
            key: tab.id, icon: T.agentIcon(tab.agent), label: tab.agent + "  ·  " + (i + 1),
            hint: tab.waiting ? qsTr("等待审批") : tab.busy ? qsTr("运行中") : tab.model || qsTr("默认模型"),
            checked: shell.page === "chat" && tab.id === current.id
        }))
        items.push({divider: true}, {key: "history", label: qsTr("打开历史会话"), icon: "history"})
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
            tip: qsTr("显示侧栏")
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
            tip: qsTr("工作区选项")
            implicitHeight: 25
            onClicked: bar.actions(this)
        }
        Item { Layout.fillWidth: true }
        ActionButton {
            visible: bar.shell.demo && bar.width > 630
            text: qsTr("演示")
            tone: T.muted
            iconSize: 13
            size: 12
            glyph: "flask-conical"
            tip: qsTr("当前为离线示例，点击添加本地项目")
            onClicked: bar.shell.openFolder()
        }
        ActionButton {
            objectName: "runCommand"
            variant: "outline"
            glyph: bar.desk.command.busy ? "square-terminal" : "play"
            arrow: !bar.shell.demo && bar.wide
            iconSize: 13
            implicitWidth: arrow ? 49 : 34
            tip: bar.shell.demo ? qsTr("体验测试审批") : qsTr("运行命令")
            enabled: !bar.shell.demo || !bar.current.busy && !bar.current.waiting
            onClicked: {
                if (bar.shell.demo) {
                    bar.shell.page = "chat"
                    bar.shell.runSample()
                } else {
                    bar.shell.page = "command"
                }
            }
        }
        ActionButton {
            variant: "outline"
            glyph: bar.shell.demo ? "folder-plus" : "folder-open"
            tip: bar.shell.demo ? qsTr("添加本地项目") : qsTr("打开工作区目录")
            implicitWidth: 35
            iconColor: T.muted
            onClicked: bar.shell.demo ? bar.shell.openFolder() : bar.desk.showFolder()
        }
        ActionButton {
            objectName: "commit"
            visible: bar.shell.demo || bar.shell.hasGit
            variant: "outline"
            glyph: bar.shell.demo ? "file-check" : "git-commit-horizontal"
            text: bar.wide ? (bar.shell.demo ? qsTr("审查") : qsTr("提交")) : ""
            iconColor: T.muted
            tip: bar.shell.demo ? qsTr("审查示例变更") : qsTr("提交暂存的变更")
            enabled: bar.shell.demo ? bar.shell.changes.length > 0 : !bar.shell.repo.busy
            onClicked: {
                if (bar.shell.demo)
                    bar.shell.inspector(bar.shell.changes[0].path, "diff")
                else
                    bar.shell.dialog("commit")
            }
        }
        ActionButton {
            visible: !bar.shell.reviewOpen
            objectName: "toggleReview"
            glyph: "panel-right"
            tip: qsTr("显示文件和变更")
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
                tip: qsTr("关闭标签")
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
                            return modelData.agent + (same > 1 ? " " + same : "")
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
                    visible: !bar.shell.demo
                    glyph: "square-terminal"
                    active: bar.shell.page === "command"
                    busy: bar.desk.command.busy
                    text: bar.desk.command.commandLine || qsTr("命令")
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
            tip: qsTr("添加智能体")
            onClicked: bar.shell.selectAgent(this)
        }
        Item { Layout.fillWidth: true; Layout.preferredWidth: 0 }
        ActionButton {
            glyph: "ellipsis"
            implicitHeight: 26
            tip: qsTr("全部标签")
            onClicked: bar.tabList(this)
        }
    }
    Rectangle { y: parent.height - 1; width: parent.width; height: 1; color: T.line }
}
