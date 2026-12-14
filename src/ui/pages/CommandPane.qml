pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../components"
import "../themes"

Item {
    id: panel
    required property var shell
    readonly property var job: shell.desk.command
    function run() {
        if (job.busy || !line.text.trim())
            return
        job.run(line.text)
    }
    onVisibleChanged: if (visible) line.forceActiveFocus()
    onJobChanged: if (line) line.text = job.commandLine
    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 16
        spacing: 11
        RowLayout {
            Layout.fillWidth: true
            Glyph { name: "square-terminal" }
            LabelText {
                text: panel.shell.current.path
                color: T.muted
                size: 13
                elide: Text.ElideLeft
                Layout.fillWidth: true
            }
            ActionButton {
                glyph: "copy"
                enabled: !!panel.job.output
                tip: qsTr("复制输出")
                onClicked: panel.shell.desk.copy(panel.job.output)
            }
            ActionButton {
                glyph: "x"
                tip: qsTr("清空命令与输出")
                enabled: !panel.job.busy
                onClicked: { panel.job.clear(); line.clear() }
            }
        }
        LabelText {
            Layout.fillWidth: true
            size: 12
            text: qsTr("直接在此目录运行本地程序，不经过 Shell。参数含空格时用双引号括起。")
            wrapMode: Text.Wrap
            color: T.muted
        }
        RowLayout {
            Layout.fillWidth: true
            Field {
                id: line
                objectName: "commandLine"
                Layout.fillWidth: true
                font.family: T.mono
                font.pixelSize: 13
                placeholderText: "git status --short"
                enabled: !panel.job.busy
                onAccepted: panel.run()
            }
            ActionButton {
                text: panel.job.busy ? qsTr("停止") : qsTr("运行")
                enabled: panel.job.busy || !!line.text.trim()
                variant: "primary"
                implicitHeight: 35
                onClicked: panel.job.busy ? panel.job.stop() : panel.run()
            }
        }
        Rectangle {
            color: T.inset
            radius: 9
            border.color: T.line
            Layout.fillHeight: true
            Layout.fillWidth: true
            PlainOutput {
                anchors.fill: parent
                text: panel.job.output
                autoscroll: true
            }
        }
        LabelText {
            color: panel.job.state === "failed" || panel.job.state === "exited" && panel.job.exitCode ? T.red : T.muted
            text: ({idle: qsTr("等待命令"), running: qsTr("运行中"), stopping: qsTr("正在停止…"),
                    stopped: qsTr("已停止"), failed: qsTr("运行失败"), exited: qsTr("退出码 %1").arg(panel.job.exitCode)})[panel.job.state] || ""
            size: 13
        }
    }
}
