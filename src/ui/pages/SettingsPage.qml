pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import "../components"
import "../themes"

ColumnLayout {
    id: settings
    required property var dialog
    readonly property var shell: dialog.shell
    readonly property var language: shell.language
    readonly property var profiles: shell.desk.profiles
    readonly property var entries: [
        {key: "system", label: qsTr("跟随系统")},
        {key: "zh_CN", label: "简体中文"},
        {key: "en", label: "English"}
    ]
    property string agent: shell.current.agent
    property var drafts: ({})
    readonly property var status: {
        const locale = language.locale
        return profiles.check(agent, path.text, agent === "ACP" ? args.text : "")
    }
    spacing: 11
    function remember() { drafts[agent] = path.text }
    function choose(name) {
        remember()
        agent = name
        path.text = drafts[name]
    }
    function save() {
        remember()
        for (const name of ["Codex", "Pi", "ACP"])
            profiles.save(name, drafts[name], name === "ACP" ? args.text : "")
        dialog.close()
    }
    Component.onCompleted: {
        for (const name of ["Codex", "Pi", "ACP"])
            drafts[name] = profiles.get(name).program
        path.text = drafts[agent]
        args.text = profiles.get("ACP").arguments
    }
    FileDialog {
        id: picker
        title: qsTr("选择智能体程序")
        options: FileDialog.DontUseNativeDialog
        onAccepted: path.text = settings.shell.desk.localPath(selectedFile)
    }
    LabelText { text: qsTr("界面语言"); strong: true; size: 13 }
    RowLayout {
        spacing: 7
        Repeater {
            model: settings.entries
            delegate: ActionButton {
                required property var modelData
                objectName: "language_" + modelData.key
                Layout.fillWidth: true
                text: modelData.label
                variant: settings.language.choice === modelData.key ? "primary" : "outline"
                implicitHeight: 34
                onClicked: settings.language.choice = modelData.key
            }
        }
    }
    Rectangle { Layout.fillWidth: true; Layout.topMargin: 5; Layout.bottomMargin: 4; color: T.line; implicitHeight: 1 }
    LabelText { text: qsTr("本地智能体"); strong: true; size: 13 }
    RowLayout {
        Layout.fillWidth: true
        spacing: 7
        Repeater {
            model: ["Codex", "Pi", "ACP"]
            delegate: ActionButton {
                required property string modelData
                Layout.fillWidth: true
                objectName: "profile_" + modelData
                text: modelData
                glyph: T.agentIcon(modelData)
                selected: settings.agent === modelData
                bold: selected
                onClicked: settings.choose(modelData)
            }
        }
    }
    LabelText { text: qsTr("可执行文件或脚本的完整路径"); color: T.muted; size: 12 }
    RowLayout {
        Layout.fillWidth: true
        Field {
            id: path
            objectName: settings.agent.toLowerCase() + "Path"
            Layout.fillWidth: true
            placeholderText: qsTr("留空时从 PATH 查找 %1").arg(settings.agent === "ACP" ? "acp-agent" : settings.agent.toLowerCase())
            onAccepted: settings.save()
        }
        ActionButton {
            glyph: "folder-open"
            variant: "outline"
            implicitHeight: 35
            tip: qsTr("选择程序")
            onClicked: picker.open()
        }
    }
    Field {
        id: args
        visible: settings.agent === "ACP"
        objectName: "acpArguments"
        Layout.fillWidth: true
        placeholderText: qsTr("启动参数（可选，请勿填写密钥）")
    }
    RowLayout {
        spacing: 6
        Layout.fillWidth: true
        Glyph {
            name: settings.status.available ? "circle-check" : "circle-alert"
            color: settings.status.available ? T.green : T.amber
            size: 14
        }
        LabelText {
            text: settings.status.available ? settings.status.executable : settings.status.error
            color: settings.status.available ? T.green : T.amber
            size: 12
            Layout.fillWidth: true
            elide: Text.ElideMiddle
            maximumLineCount: 2
            wrapMode: Text.Wrap
        }
    }
    LabelText {
        text: qsTr("仅检查本地程序。请在终端完成登录，保存的路径会从下一轮对话开始使用。")
        size: 12
        color: T.muted
        Layout.fillWidth: true
        wrapMode: Text.Wrap
    }
    RowLayout {
        Layout.topMargin: 6
        Layout.fillWidth: true
        LabelText {
            size: 12
            text: "Relay  " + Qt.application.version
            color: T.muted
        }
        Item { Layout.fillWidth: true }
        ActionButton {
            text: qsTr("关闭")
            onClicked: settings.dialog.close()
        }
        ActionButton {
            objectName: "saveSettings"
            variant: "primary"
            text: qsTr("保存配置")
            implicitHeight: 34
            onClicked: settings.save()
        }
    }
}
