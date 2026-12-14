pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic
import "../../components"
import "../../themes"

Rectangle {
    id: composer
    required property var shell
    readonly property var desk: shell.desk
    readonly property var current: shell.current
    readonly property bool compact: width < 520
    readonly property bool narrow: width < 410
    readonly property bool shortWindow: shell.height < 720
    readonly property string writableLabel: current.agent === "Codex" ? qsTr("项目可写")
                                          : current.agent === "Pi" ? qsTr("允许写入") : qsTr("由 ACP 管理")
    readonly property string permission: shell.demo ? qsTr("模拟审批") : current.writable ? writableLabel
                                       : current.agent === "ACP" ? qsTr("尚未授权") : qsTr("只读")
    readonly property var reasoning: [
        {key: "", label: qsTr("自动")},
        {key: "low", label: qsTr("低")},
        {key: "medium", label: qsTr("中")},
        {key: "high", label: qsTr("高")}
    ]
    readonly property var shortcuts: [
        {key: "new", label: qsTr("新建工作区"), icon: "plus"},
        {key: "history", label: qsTr("历史记录"), icon: "history"},
        {key: "files", label: qsTr("查看文件和变更"), icon: "files"},
        {key: "model", label: qsTr("设置模型"), icon: "brain"},
        {key: "settings", label: qsTr("打开设置"), icon: "settings"}
    ]
    property bool restoring: false
    property string hiddenToken: ""
    readonly property string token: {
        const before = editor.text.slice(0, editor.cursorPosition)
        const cmd = before.match(/^\/[a-z]*$/i)
        const file = before.match(/(?:^|\s)(@[^\s@]*)$/)
        return cmd ? cmd[0] : file ? file[1] : ""
    }
    readonly property var suggestions: {
        if (!token || token === hiddenToken || !editor.activeFocus || editor.inputMethodComposing)
            return []
        const q = token.slice(1).toLowerCase()
        if (token[0] === "/")
            return shortcuts.filter(option => option.key.startsWith(q))
        const files = shell.demo ? shell.changes.map(file => file.path) : shell.repo.files
        const result = []
        for (const path of files) {
            if (path.toLowerCase().includes(q))
                result.push({key: path, label: path, icon: "file-code"})
            if (result.length === 8)
                break
        }
        return result
    }
    signal submitted()
    implicitHeight: box.implicitHeight + 18
    color: T.inset
    radius: 13
    border.color: editor.activeFocus ? "#d4d4d8" : T.line
    onTokenChanged: hiddenToken = ""
    onSuggestionsChanged: options.currentIndex = 0

    function focusEditor() { editor.forceActiveFocus() }
    function restore() {
        restoring = true
        editor.text = current.draft || ""
        editor.cursorPosition = editor.length
        restoring = false
    }
    function submit() {
        if (editor.inputMethodComposing || !editor.text.trim() || current.busy)
            return
        if (current.waiting) {
            shell.toast(qsTr("请先处理审批请求。"))
            return
        }
        if (desk.send(editor.text)) {
            editor.clear()
            submitted()
        }
        focusEditor()
    }
    function suggestTest() {
        if (editor.text.trim()) {
            editor.insert(editor.cursorPosition, " " + qsTr("运行测试"))
            focusEditor()
        } else {
            editor.text = qsTr("运行测试")
            submit()
        }
    }
    function insertReference(path) {
        const space = editor.cursorPosition === 0 || /\s$/.test(editor.text.slice(0, editor.cursorPosition)) ? "" : " "
        const tag = /\s/.test(path) ? JSON.stringify(path) : path
        editor.insert(editor.cursorPosition, space + "@" + tag + " ")
        focusEditor()
    }
    function confirmSuggestion(row) {
        const choice = suggestions[row]
        if (!choice)
            return
        const file = token[0] === "@"
        editor.remove(editor.cursorPosition - token.length, editor.cursorPosition)
        if (file)
            insertReference(choice.key)
        else if (choice.key === "new")
            shell.dialog("workspace")
        else if (choice.key === "files") {
            if (!shell.reviewOpen)
                shell.toggleReview()
        } else
            shell.dialog(choice.key)
    }
    function permissionPicker(anchor) {
        if (shell.demo) {
            suggestTest()
            return
        }
        const acp = current.agent === "ACP"
        const options = [
            {key: "read", label: acp ? qsTr("停用 ACP") : qsTr("只读"), icon: "lock", checked: !current.writable},
            {key: "write", label: writableLabel, icon: "shield-alert", checked: !!current.writable}
        ]
        shell.choices(anchor, options, key => {
            if (key === "write" && current.agent !== "Codex" && !current.writable)
                shell.dialog("permission")
            else
                desk.configure(current.model || "", key === "write", current.effort || "")
        })
    }
    function plus(anchor) {
        const choices = [
            {key: "file", label: qsTr("引用文件"), icon: "at-sign"},
            {key: "commands", label: qsTr("快捷命令"), icon: "square-terminal"},
            {key: "agent", label: qsTr("添加智能体"), icon: "bot"}
        ]
        if (shell.demo)
            choices.push({key: "project", label: qsTr("添加本地项目"), icon: "folder-plus"})
        shell.choices(anchor, choices, key => {
            if (key === "agent")
                shell.selectAgent(anchor)
            else if (key === "project")
                shell.openFolder()
            else if (key === "commands") {
                shell.choices(anchor, shortcuts, choice => {
                    if (choice === "files") {
                        if (!shell.reviewOpen)
                            shell.toggleReview()
                    } else
                        shell.dialog(choice === "new" ? "workspace" : choice)
                })
            } else {
                focusEditor()
                editor.insert(editor.cursorPosition, editor.cursorPosition === 0 ? "@" : " @")
            }
        })
    }

    Component.onCompleted: restore()
    Connections {
        target: composer.desk
        function onSelected() { composer.restore() }
    }
    component Selector: ActionButton {
        implicitHeight: 28
        iconSize: 14
        size: 12
        arrow: !!text
        tone: hovered ? T.ink : T.muted
        enabled: !composer.current.busy
    }
    ColumnLayout {
        id: box
        anchors.fill: parent
        anchors.margins: 9
        spacing: 7
        ScrollView {
            Layout.fillWidth: true
            Layout.leftMargin: 6
            Layout.rightMargin: 4
            Layout.preferredHeight: Math.max(composer.shortWindow ? 30 : 40, Math.min(composer.shortWindow ? 87 : 148, editor.implicitHeight))
            contentWidth: availableWidth
            clip: true
            ScrollBar.horizontal.policy: ScrollBar.AlwaysOff
            TextArea {
                id: editor
                objectName: "editor"
                color: T.ink
                font.family: T.sans
                font.hintingPreference: Font.PreferNoHinting
                font.pixelSize: 14
                padding: 0
                topPadding: 4
                selectByMouse: true
                wrapMode: TextEdit.Wrap
                textFormat: TextEdit.PlainText
                selectionColor: T.selection
                selectedTextColor: T.ink
                placeholderText: composer.compact ? qsTr("发送消息给 %1…").arg(composer.current.agent)
                    : qsTr("发送消息给 %1，用 @ 引用文件或 / 使用快捷命令").arg(composer.current.agent)
                placeholderTextColor: "#a3a3aa"
                Accessible.name: qsTr("输入消息")
                background: null
                onTextChanged: if (!composer.restoring) composer.desk.saveDraft(text)
                Keys.onShortcutOverride: event => {
                    if (event.key === Qt.Key_Escape && (completion.visible || inputMethodComposing))
                        event.accepted = true
                }
                Keys.onPressed: event => {
                    if (inputMethodComposing)
                        return
                    if (completion.visible) {
                        if ([Qt.Key_Up, Qt.Key_Down].includes(event.key)) {
                            options.currentIndex = (options.currentIndex + (event.key === Qt.Key_Up ? -1 : 1) + options.count) % options.count
                            event.accepted = true
                            return
                        }
                        if (event.key === Qt.Key_Escape) {
                            composer.hiddenToken = composer.token
                            event.accepted = true
                            return
                        }
                        if ([Qt.Key_Tab, Qt.Key_Return, Qt.Key_Enter].includes(event.key) && !event.modifiers) {
                            event.accepted = true
                            composer.confirmSuggestion(options.currentIndex)
                            return
                        }
                    }
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                        event.accepted = true
                        composer.submit()
                    }
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 1
            ActionButton {
                implicitHeight: 28
                glyph: "plus"
                iconSize: 17
                tip: qsTr("添加上下文")
                onClicked: composer.plus(this)
            }
            Selector {
                objectName: "model"
                glyph: T.agentIcon(composer.current.agent)
                text: {
                    const name = composer.current.model || (composer.shell.demo ? qsTr("演示模型") : qsTr("默认模型"))
                    const limit = composer.compact ? 10 : 19
                    return composer.narrow ? "" : name.length > limit ? name.slice(0, limit - 1) + "…" : name
                }
                tip: composer.current.model || qsTr("设置模型")
                onClicked: composer.shell.dialog("model")
            }
            Selector {
                objectName: "effort"
                visible: composer.current.agent !== "ACP"
                glyph: "brain"
                text: composer.compact ? "" : (composer.reasoning.find(row => row.key === (composer.current.effort || ""))?.label || "")
                tip: qsTr("推理强度")
                onClicked: composer.shell.choices(this, composer.reasoning.map(row => ({
                    key: row.key, label: row.label, checked: (composer.current.effort || "") === row.key
                })), key => composer.desk.configure(composer.current.model || "", !!composer.current.writable, key), 156)
            }
            Selector {
                objectName: "permission"
                glyph: composer.current.writable ? "shield-alert" : "shield-check"
                iconColor: composer.current.writable ? T.amber : T.muted
                text: composer.narrow ? "" : composer.permission
                tip: composer.shell.demo ? qsTr("体验测试审批") : composer.permission
                enabled: !composer.current.busy && !composer.current.waiting
                onClicked: composer.permissionPicker(this)
            }
            Item { Layout.fillWidth: true }
            ActionButton {
                visible: !composer.compact
                glyph: "list-checks"
                implicitHeight: 28
                tip: qsTr("查看文件和变更")
                onClicked: composer.shell.toggleReview()
            }
            ActionButton {
                objectName: "submit"
                implicitHeight: 29
                implicitWidth: 29
                glyph: composer.current.busy ? "square" : "arrow-up"
                iconSize: composer.current.busy ? 14 : 17
                variant: "primary"
                radius: 15
                opacity: enabled ? 1 : 0.29
                tip: composer.current.busy ? qsTr("停止生成") + "  Esc" : qsTr("发送") + "  Enter"
                enabled: composer.current.busy ? !composer.current.stopping : !!editor.text.trim() && !composer.current.waiting
                onClicked: composer.current.busy ? composer.desk.stop() : composer.submit()
            }
        }
    }
    Rectangle {
        id: completion
        objectName: "completion"
        visible: composer.suggestions.length > 0
        z: 5
        width: parent.width
        height: Math.min(190, options.count * 32 + 10)
        y: -height - 5
        radius: 10
        border.color: T.line
        ListView {
            id: options
            anchors.fill: parent
            anchors.margins: 5
            model: composer.suggestions
            boundsBehavior: Flickable.StopAtBounds
            clip: true
            delegate: AbstractButton {
                id: option
                focusPolicy: Qt.NoFocus
                objectName: "suggestion_" + index
                required property var modelData
                required property int index
                width: options.width
                height: 32
                padding: 6
                hoverEnabled: true
                Accessible.name: modelData.label
                background: Rectangle { color: option.hovered || options.currentIndex === option.index ? T.surface : "white"; radius: 6 }
                contentItem: RowLayout {
                    spacing: 9
                    Glyph { name: option.modelData.icon; size: 14 }
                    LabelText {
                        Layout.fillWidth: true
                        size: 13
                        elide: Text.ElideMiddle
                        text: (composer.token.startsWith("/") ? "/" + option.modelData.key + "   " : "") + option.modelData.label
                    }
                }
                onClicked: composer.confirmSuggestion(index)
            }
        }
    }
}
