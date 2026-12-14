pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../pages"
import "../themes"

Popup {
    id: dialog
    required property var shell
    readonly property var desk: shell.desk
    readonly property var current: shell.current
    property string page: ""
    property var targetSession
    readonly property bool sameSession: current.id === targetSession
    onSameSessionChanged: {
        if (visible && !sameSession && ["permission", "model", "rename", "commit", "worktree"].includes(page))
            close()
    }
    readonly property var titles: ({
        history: qsTr("历史记录"), settings: qsTr("设置"), shortcuts: qsTr("键盘快捷键"),
        workspace: qsTr("新建工作区"), rename: qsTr("重命名工作区"), model: qsTr("设置模型"),
        worktree: qsTr("新建 Git 工作树"), commit: qsTr("提交变更"),
        permission: qsTr("确认权限"), quit: qsTr("退出 Relay")
    })
    function show(key) {
        targetSession = current.id
        page = key
        open()
        Qt.callLater(focusInput, body.item)
    }
    function focusInput(form: var) {
        if (visible && form && form === body.item && form.focusInitial)
            form.focusInitial()
    }
    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(shell.width - 52, page === "history" ? 535 : page === "settings" ? 510 : 470)
    modal: true
    focus: true
    padding: 20
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: page = ""
    Overlay.modal: Rectangle { color: "#3007070a" }
    background: Rectangle { radius: 15; color: "white"; border.color: T.line }
    contentItem: ColumnLayout {
        spacing: 15
        RowLayout {
            Layout.fillWidth: true
            LabelText { text: dialog.titles[dialog.page] || ""; strong: true; size: 17; Layout.fillWidth: true }
            ActionButton { glyph: "x"; implicitHeight: 27; tip: qsTr("关闭"); onClicked: dialog.close() }
        }
        Loader {
            id: body
            Layout.fillWidth: true
            active: !!dialog.page
            sourceComponent: {
                switch (dialog.page) {
                case "history": return history
                case "settings": return settings
                case "workspace": return workspace
                case "shortcuts": return shortcuts
                case "worktree": case "commit": return git
                case "model": case "rename": return edit
                default: return confirmation
                }
            }
        }
    }
    Component { id: history; HistoryPage { dialog: dialog } }
    Component { id: settings; SettingsPage { dialog: dialog } }
    Component { id: workspace; WorkspaceForm { dialog: dialog } }
    Component { id: git; GitForm { dialog: dialog } }
    Component {
        id: edit
        ColumnLayout {
            id: form
            readonly property bool model: dialog.page === "model"
            function focusInitial() {
                name.forceActiveFocus()
                name.selectAll()
            }
            function save() {
                if (model)
                    dialog.desk.configure(name.text, !!dialog.current.writable, dialog.current.effort || "")
                else
                    dialog.desk.rename(name.text)
                dialog.close()
            }
            spacing: 10
            Field {
                id: name
                objectName: "name"
                Layout.fillWidth: true
                text: form.model ? dialog.current.model || "" : dialog.current.title
                maximumLength: form.model ? 240 : 96
                placeholderText: form.model ? qsTr("模型 ID，留空使用默认值") : qsTr("工作区名称")
                onAccepted: if (form.model || text.trim()) form.save()
            }
            LabelText {
                Layout.fillWidth: true
                color: T.muted
                wrapMode: Text.Wrap
                size: 13
                text: form.model ? dialog.shell.demo ? qsTr("演示中只保留选项，不调用真实模型。")
                     : qsTr("请使用 %1 支持的模型 ID。下一轮对话开始生效。").arg(dialog.current.agent) : dialog.current.path
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: 6
                Item { Layout.fillWidth: true }
                ActionButton { text: qsTr("取消"); onClicked: dialog.close() }
                ActionButton {
                    variant: "primary"
                    objectName: "saveName"
                    text: qsTr("保存")
                    enabled: form.model || !!name.text.trim()
                    implicitHeight: 34
                    onClicked: form.save()
                }
            }
        }
    }
    Component {
        id: confirmation
        ColumnLayout {
            id: confirm
            readonly property bool quit: dialog.page === "quit"
            spacing: 16
            LabelText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                lineHeight: 1.35
                color: T.body
                text: confirm.quit ? qsTr("还有运行中的智能体或本地命令。退出时会停止这些任务，并保留已有消息。")
                    : dialog.current.agent === "Pi"
                    ? qsTr("Pi 将能使用本地工具和扩展。它可以执行命令、访问网络和修改项目外的文件，部分操作不会请求审批。Relay 不提供系统级沙箱。仅在信任该项目和程序时允许。")
                    : qsTr("文件、命令和网络权限都由外部 ACP 程序管理。它可能直接操作项目外的文件，部分操作不会请求审批。仅在信任该项目和程序时允许。")
            }
            RowLayout {
                Layout.fillWidth: true
                Item { Layout.fillWidth: true }
                ActionButton { text: qsTr("取消"); onClicked: dialog.close() }
                ActionButton {
                    objectName: "confirm"
                    enabled: confirm.quit || dialog.sameSession
                    variant: "primary"
                    implicitHeight: 34
                    text: confirm.quit ? qsTr("停止并退出") : qsTr("允许此会话")
                    onClicked: {
                        if (confirm.quit) {
                            dialog.shell.finish()
                        } else {
                            dialog.desk.configure(dialog.current.model || "", true, dialog.current.effort || "")
                        }
                        dialog.close()
                    }
                }
            }
        }
    }
    Component {
        id: shortcuts
        ColumnLayout {
            spacing: 10
            Repeater {
                model: [
                    [qsTr("新建工作区"), T.ctrl + "+N"], [qsTr("添加项目"), T.ctrl + "+O"],
                    [qsTr("历史记录"), T.ctrl + "+K"], [qsTr("新建同类智能体标签"), T.ctrl + "+T"],
                    [qsTr("切换智能体"), T.ctrl + "+Tab"], [qsTr("关闭标签"), T.ctrl + "+W"],
                    [qsTr("切换侧栏"), T.ctrl + "+B"], [qsTr("切换文件面板"), T.ctrl + "+Shift+D"],
                    [qsTr("聚焦输入框"), T.ctrl + "+L"], [qsTr("运行命令"), T.ctrl + "+`"],
                    [qsTr("设置"), T.ctrl + "+,"], [qsTr("发送 / 换行"), "Enter / Shift+Enter"],
                    [qsTr("刷新文件和变更"), "F5"], [qsTr("关闭面板或停止生成"), "Esc"]
                ]
                delegate: RowLayout {
                    id: shortcut
                    required property var modelData
                    Layout.fillWidth: true
                    LabelText { text: shortcut.modelData[0]; size: 13; Layout.fillWidth: true }
                    LabelText { text: shortcut.modelData[1]; color: T.muted; size: 12; font.family: T.mono }
                }
            }
        }
    }
}
