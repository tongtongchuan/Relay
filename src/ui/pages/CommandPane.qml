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
                tip: qsTr("Copy output")
                onClicked: panel.shell.desk.copy(panel.job.output)
            }
            ActionButton {
                glyph: "x"
                tip: qsTr("Clear command and output")
                enabled: !panel.job.busy
                onClicked: { panel.job.clear(); line.clear() }
            }
        }
        LabelText {
            Layout.fillWidth: true
            size: 12
            text: qsTr("Run a local program directly in this directory without a shell. Use double quotes around arguments that contain spaces.")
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
                text: panel.job.busy ? qsTr("Stop") : qsTr("Run")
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
            text: ({idle: qsTr("Ready"), running: qsTr("Running"), stopping: qsTr("Stopping…"),
                    stopped: qsTr("Stopped"), failed: qsTr("Failed"), exited: qsTr("Exit code %1").arg(panel.job.exitCode)})[panel.job.state] || ""
            size: 13
        }
    }
}
