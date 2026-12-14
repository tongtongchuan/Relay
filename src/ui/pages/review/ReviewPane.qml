pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

Rectangle {
    id: pane
    required property var shell
    readonly property var desk: shell.desk
    readonly property var repo: shell.repo
    readonly property bool gitChanges: shell.hasGit && mode !== "agent"
    // The first Git scan is asynchronous. Respect manual tab choices on subsequent refreshes.
    property string selectedView: ""
    readonly property string view: selectedView || (shell.demo || shell.changes.length ? "changes" : "files")
    property string mode: "diff"
    readonly property string previewMode: view === "files" ? "file" : mode
    property bool filtering: false
    property bool showHistory: false
    property string location: ""
    readonly property var diffs: mode === "agent" ? desk.changes : shell.changes
    readonly property var filtered: mode === "staged" ? diffs.filter(f => f.staged)
        : mode === "unstaged" ? diffs.filter(f => f.unstaged) : diffs
    readonly property bool hasCounts: view === "changes" && !["staged", "unstaged"].includes(mode)
    readonly property int added: hasCounts ? filtered.reduce((n, f) => n + f.added, 0) : 0
    readonly property int removed: hasCounts ? filtered.reduce((n, f) => n + f.removed, 0) : 0
    color: T.surface

    function rebuild() {
        if (location !== shell.current.path) {
            tree.load([], [], "file")
            location = shell.current.path
            mode = "diff"
            showHistory = false
            hideFilter()
            selectedView = ""
        }
        if (mode !== "diff" && (!shell.hasGit || mode === "agent" && desk.changes.length === 0))
            mode = "diff"
        const files = shell.demo ? shell.changes.map(f => f.path) : repo.files
        tree.load(files, view === "files" ? shell.changes : filtered, previewMode)
    }
    function open(row, path, folder) {
        if (folder)
            tree.toggle(row)
        else {
            selectedView = view
            shell.inspector(path, previewMode)
        }
    }
    function hideFilter() {
        filtering = false
        filterInput.clear()
    }
    function filterFiles() {
        filtering = true
        filterInput.forceActiveFocus()
    }
    function modeLabel(key) {
        return ({diff: shell.demo || !shell.hasGit ? qsTr("会话变更") : qsTr("未提交"),
                 agent: qsTr("会话变更"), staged: qsTr("已暂存"), unstaged: qsTr("未暂存")})[key]
    }
    function selectMode(next) {
        if (mode === next)
            return
        mode = next
        if (shell.page !== "preview" || !["diff", "staged", "unstaged", "agent"].includes(shell.previewMode))
            return
        if (filtered.some(change => change.path === shell.previewPath))
            shell.inspector(shell.previewPath, mode)
        else
            shell.closePreview()
    }
    function changeFilter(anchor) {
        const modes = ["diff", "staged", "unstaged"]
        if (desk.changes.length)
            modes.push("agent")
        shell.choices(anchor, modes.map(item => ({key: item, label: modeLabel(item), checked: mode === item})),
                      selectMode, 185)
    }
    function more(anchor) {
        let items = [
            {key: "filter", label: qsTr("筛选文件"), icon: "search"},
            {key: "collapse", label: qsTr("全部折叠"), icon: "list-collapse"},
            {key: "expand", label: qsTr("全部展开"), icon: "list-tree"}
        ]
        if (shell.hasGit)
            items.push({divider: true}, {key: "worktree", label: qsTr("新建 Git 工作树"), icon: "git-branch-plus"})
        shell.choices(anchor, items, key => {
            if (key === "filter")
                filterFiles()
            else if (key === "worktree")
                shell.dialog("worktree")
            else if (key === "collapse")
                tree.collapseAll()
            else
                tree.expandAll()
        })
    }
    Component.onCompleted: rebuild()
    onViewChanged: Qt.callLater(rebuild)
    onModeChanged: Qt.callLater(rebuild)
    Connections {
        target: pane.repo
        function onUpdated() { Qt.callLater(pane.rebuild) }
    }
    Connections {
        target: pane.desk
        function onChangesChanged() {
            if (!pane.shell.hasGit || pane.mode === "agent")
                Qt.callLater(pane.rebuild)
        }
        function onSelected() { if (pane.location !== pane.shell.current.path) Qt.callLater(pane.rebuild) }
    }
    readonly property var tree: desk.fileTree
    Binding { target: pane.tree; property: "filter"; value: filterInput.text }
    component PanelTab: ActionButton {
        size: 13
        iconSize: 14
        tone: selected || hovered ? T.ink : T.muted
        fill: "transparent"
    }
    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: 1
        spacing: 0
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 9
            Layout.rightMargin: 8
            Layout.preferredHeight: T.header
            spacing: 2
            PanelTab {
                objectName: "filesTab"
                glyph: "files"
                text: qsTr("文件")
                selected: pane.view === "files"
                onClicked: pane.selectedView = "files"
            }
            PanelTab {
                objectName: "changesTab"
                glyph: "file-diff"
                text: qsTr("变更")
                selected: pane.view === "changes"
                onClicked: pane.selectedView = "changes"
            }
            Item { Layout.fillWidth: true }
            ActionButton {
                glyph: "search"
                iconSize: 14
                tip: qsTr("筛选文件")
                onClicked: pane.filtering ? pane.hideFilter() : pane.filterFiles()
            }
            ActionButton {
                glyph: "panel-right"
                tip: qsTr("收起文件面板")
                onClicked: pane.shell.toggleReview()
            }
        }
        Rectangle { color: T.line; Layout.fillWidth: true; implicitHeight: 1 }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 15
            Layout.rightMargin: 10
            Layout.preferredHeight: T.tabs - 1
            spacing: 6
            Glyph { name: pane.shell.hasGit || pane.shell.demo ? "git-branch" : "folder"; size: 13 }
            LabelText {
                id: branch
                size: 13
                text: pane.shell.demo ? "main" : pane.repo.branch || pane.shell.current.name
                color: T.muted
                elide: Text.ElideMiddle
                Layout.maximumWidth: pane.width - 88
                TapHandler { enabled: pane.shell.hasGit; onTapped: pane.shell.dialog("worktree") }
            }
            ActionButton {
                visible: pane.shell.hasGit
                glyph: "chevron-down"
                iconSize: 12
                implicitHeight: 22
                tip: qsTr("从分支新建工作树")
                onClicked: pane.shell.dialog("worktree")
            }
            Item { Layout.fillWidth: true }
            ActionButton {
                visible: pane.shell.hasGit
                objectName: "worktree"
                glyph: "git-branch-plus"
                tip: qsTr("新建 Git 工作树")
                iconSize: 14
                implicitHeight: 26
                onClicked: pane.shell.dialog("worktree")
            }
            LabelText {
                visible: pane.shell.demo
                text: qsTr("示例")
                color: T.muted
                size: 11
                Layout.rightMargin: 7
            }
        }
        Rectangle { color: T.line; Layout.fillWidth: true; implicitHeight: 1 }
        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 39
            Layout.leftMargin: 15
            Layout.rightMargin: 7
            spacing: 5
            LabelText {
                size: 13
                color: T.muted
                text: pane.view === "files" ? pane.shell.current.name : pane.modeLabel(pane.mode)
                elide: Text.ElideRight
                Layout.maximumWidth: Math.max(55, pane.width - stats.width - 111)
                TapHandler { enabled: pane.shell.hasGit && pane.view === "changes"; onTapped: pane.changeFilter(parent) }
            }
            ActionButton {
                visible: pane.shell.hasGit && pane.view === "changes"
                objectName: "changeFilter"
                implicitHeight: 19
                glyph: "chevron-down"
                iconSize: 12
                tip: qsTr("筛选变更")
                onClicked: pane.changeFilter(this)
            }
            Row {
                id: stats
                visible: pane.hasCounts && !!pane.filtered.length
                spacing: 5
                Layout.leftMargin: 4
                LabelText { text: "+" + T.compactNumber(pane.added); size: 12; color: T.green }
                LabelText { text: "−" + T.compactNumber(pane.removed); size: 12; color: T.red }
            }
            Item { Layout.fillWidth: true }
            ActionButton {
                objectName: "refreshRepo"
                visible: !pane.shell.demo
                enabled: !pane.repo.busy
                tip: qsTr("刷新工作区")
                implicitHeight: 24
                glyph: pane.repo.busy ? "loader-circle" : "refresh-cw"
                iconSize: 14
                onClicked: pane.repo.refresh()
            }
            ActionButton {
                glyph: "ellipsis"
                tip: qsTr("文件选项")
                implicitHeight: 24
                onClicked: pane.more(this)
            }
        }
        Field {
            id: filterInput
            visible: pane.filtering
            objectName: "fileFilter"
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 10
            Layout.bottomMargin: 8
            implicitHeight: 31
            rightPadding: 33
            placeholderText: qsTr("筛选路径")
            Keys.onShortcutOverride: event => { if (event.key === Qt.Key_Escape) event.accepted = true }
            Keys.onEscapePressed: pane.hideFilter()
            ActionButton {
                anchors.verticalCenter: parent.verticalCenter
                anchors.right: parent.right
                tip: qsTr("清除筛选")
                implicitHeight: 26
                glyph: "x"
                onClicked: pane.hideFilter()
            }
        }
        LabelText {
            Layout.fillWidth: true
            Layout.leftMargin: 15
            Layout.rightMargin: 12
            Layout.bottomMargin: 7
            text: pane.repo.error || (pane.desk.changesLimited && pane.view === "changes" && !pane.gitChanges
                                      ? qsTr("会话变更超过上限，仅显示前 30,000 个文件。") : "")
            visible: !!text
            color: T.red
            size: 12
            wrapMode: Text.Wrap
            maximumLineCount: 3
            elide: Text.ElideRight
            ToolTip.text: text
            ToolTip.visible: errorHover.hovered
            HoverHandler { id: errorHover }
        }
        ListView {
            id: list
            objectName: "tree"
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.leftMargin: 7
            Layout.rightMargin: 5
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: pane.tree
            ScrollBar.vertical: ScrollBar { width: 6 }
            delegate: TreeRow { panel: pane; width: list.width - 2 }
            LabelText {
                y: 30
                width: parent.width - 24
                anchors.horizontalCenter: parent.horizontalCenter
                horizontalAlignment: Text.AlignHCenter
                visible: list.count === 0 && !pane.repo.error
                wrapMode: Text.Wrap
                text: pane.repo.busy || pane.desk.parsing ? qsTr("正在读取项目…") : filterInput.text ? qsTr("没有匹配的文件")
                    : pane.view === "changes" ? qsTr("暂无变更") : qsTr("文件夹为空")
                color: T.muted
                size: 13
            }
        }
        Rectangle { color: T.line; Layout.fillWidth: true; implicitHeight: 1 }
        ActionButton {
            objectName: "commits"
            Layout.fillWidth: true
            implicitHeight: 39
            radius: 0
            glyph: pane.showHistory ? "chevron-down" : "chevron-right"
            iconColor: T.muted
            text: qsTr("提交历史")
            alignLeft: true
            onClicked: pane.showHistory = !pane.showHistory
        }
        ListView {
            id: log
            Layout.fillWidth: true
            Layout.preferredHeight: count ? Math.min(232, pane.height * 0.34) : 52
            Layout.leftMargin: 6
            Layout.rightMargin: 6
            clip: true
            visible: pane.showHistory
            model: pane.repo.commits
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ScrollBar { width: 6 }
            LabelText {
                visible: !log.count
                x: 13
                text: pane.shell.demo ? qsTr("添加本地 Git 项目后可查看提交。") : qsTr("暂无提交")
                color: T.muted
                size: 12
            }
            delegate: AbstractButton {
                id: commit
                required property var modelData
                required property int index
                objectName: "commit_" + index
                width: log.width
                height: 49
                hoverEnabled: true
                Accessible.name: modelData.subject
                background: Rectangle { radius: 6; color: commit.hovered || commit.visualFocus ? T.hover : "transparent" }
                contentItem: Column {
                    spacing: 2
                    leftPadding: 9
                    topPadding: 5
                    LabelText { text: commit.modelData.subject; elide: Text.ElideRight; width: parent.width - 16; size: 13 }
                    LabelText {
                        width: parent.width - 16
                        text: commit.modelData.shortId + " · " + commit.modelData.author + " · " + commit.modelData.date.slice(0, 10)
                        size: 11
                        color: T.muted
                        elide: Text.ElideRight
                    }
                }
                onClicked: pane.shell.inspector(modelData.id, "commit")
            }
        }
    }
    Rectangle { height: parent.height; width: 1; color: T.line }
}
