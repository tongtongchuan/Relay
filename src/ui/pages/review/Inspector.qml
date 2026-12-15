pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

Item {
    id: panel
    required property var shell
    readonly property var dataView: shell.preview
    readonly property var files: dataView.files || []
    readonly property bool sourceFile: shell.previewMode === "file" && !shell.sessionDiff.path
    readonly property bool commit: shell.previewMode === "commit"
    readonly property var selected: files[fileIndex] || dataView
    readonly property var rows: {
        if (dataView.error || selected.binary || !dataView.text)
            return []
        if (sourceFile) {
            const lines = dataView.text.split("\n")
            if (lines[lines.length - 1] === "")
                lines.pop()
            return lines
        }
        return selected.lines || []
    }
    readonly property string path: selected.path || shell.previewPath
    readonly property bool ready: dataView.path === shell.previewPath && (shell.sessionDiff.path || dataView.mode === shell.previewMode)
    property int fileIndex: 0
    property bool raw: false
    property bool wrap: true
    onDataViewChanged: {
        fileIndex = 0
        raw = false
        code.positionViewAtBeginning()
    }
    onFileIndexChanged: code.positionViewAtBeginning()
    function fileMenu(anchor) {
        const entries = files.map((file, i) => ({
            key: i, label: file.path, checked: i === fileIndex, icon: "file-diff",
            hint: file.binary ? qsTr("Binary file") : qsTr("+%1  −%2").arg(file.added).arg(file.removed)
        }))
        shell.choices(anchor, entries, i => fileIndex = i, Math.min(width - 24, 450))
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 0
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 15
            Layout.rightMargin: 10
            Layout.preferredHeight: 44
            spacing: 5
            FileBadge { filename: panel.path }
            LabelText {
                Layout.fillWidth: true
                text: panel.path
                size: 13
                elide: Text.ElideMiddle
                ToolTip.visible: fileHover.hovered
                ToolTip.text: text
                HoverHandler { id: fileHover }
            }
            ActionButton {
                visible: panel.files.length > 1 && !panel.raw
                text: qsTr("%1 / %2").arg(panel.fileIndex + 1).arg(panel.files.length)
                arrow: true
                size: 12
                tip: qsTr("Select a file in this commit")
                onClicked: panel.fileMenu(this)
            }
            ActionButton {
                objectName: "referenceFile"
                visible: !panel.commit
                glyph: "at-sign"
                tip: qsTr("Reference in message")
                onClicked: panel.shell.attach(panel.path)
            }
            ActionButton {
                visible: !panel.raw
                glyph: "wrap-text"
                selected: panel.wrap
                tip: qsTr("Wrap lines")
                onClicked: panel.wrap = !panel.wrap
            }
            ActionButton {
                objectName: "raw"
                glyph: "code"
                selected: panel.raw
                tip: qsTr("Toggle raw text")
                onClicked: panel.raw = !panel.raw
            }
            ActionButton {
                glyph: "copy"
                enabled: !!panel.dataView.text
                tip: qsTr("Copy raw text")
                onClicked: panel.shell.desk.copy(panel.dataView.text)
            }
            ActionButton {
                objectName: "closePreview"
                glyph: "x"
                tip: qsTr("Close preview")
                onClicked: panel.shell.closePreview()
            }
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: T.line }
        LabelText {
            visible: !!panel.dataView.truncated
            text: qsTr("This file is large. Only the first part is shown.")
            color: T.amber
            size: 12
            Layout.margins: 10
        }
        LabelText {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.margins: 24
            visible: !panel.ready || !!panel.dataView.error || !panel.raw && !panel.rows.length
            color: panel.dataView.error ? T.red : T.muted
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: !panel.ready ? qsTr("Loading…") : panel.dataView.error ? panel.dataView.error
                  : panel.selected.binary ? qsTr("Binary files cannot be previewed as text.")
                  : panel.sourceFile ? qsTr("Empty file") : qsTr("No line changes to show.")
        }
        PlainOutput {
            visible: panel.ready && panel.raw && !panel.dataView.error
            Layout.fillWidth: true
            Layout.fillHeight: true
            text: visible ? panel.dataView.text || "" : ""
        }
        ListView {
            id: code
            objectName: "inspectorLines"
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: panel.ready && !panel.raw && panel.rows.length > 0
            clip: true
            model: visible ? panel.rows : []
            cacheBuffer: 450
            boundsBehavior: Flickable.StopAtBounds
            contentWidth: panel.wrap ? width : Math.max(width, measuredWidth)
            property int measuredWidth: 0
            onModelChanged: { measuredWidth = width; contentX = 0 }
            onContentWidthChanged: if (contentWidth <= width) contentX = 0
            flickableDirection: panel.wrap ? Flickable.VerticalFlick : Flickable.AutoFlickDirection
            ScrollBar.vertical: ScrollBar { width: 9 }
            ScrollBar.horizontal: ScrollBar { height: 9; policy: panel.wrap ? ScrollBar.AlwaysOff : ScrollBar.AsNeeded }
            delegate: Rectangle {
                id: row
                required property var modelData
                required property int index
                readonly property string mark: panel.sourceFile ? "" : modelData.sign || ""
                readonly property string value: panel.sourceFile ? String(modelData) : modelData.text || ""
                width: code.contentWidth
                height: Math.max(23, sourceText.implicitHeight + 5)
                objectName: "codeRow" + index
                color: mark === "+" ? "#e8f8ed" : mark === "-" ? "#fff0ef" : mark === "@" ? "#f2f5fa" : "white"
                Row {
                    anchors.left: parent.left
                    anchors.top: parent.top
                    anchors.topMargin: 3
                    spacing: 5
                    LabelText {
                        visible: !panel.sourceFile
                        width: 37
                        horizontalAlignment: Text.AlignRight
                        text: row.modelData.old || ""
                        color: T.soft
                        font.family: T.mono
                        size: 11
                    }
                    LabelText {
                        width: 40
                        horizontalAlignment: Text.AlignRight
                        text: panel.sourceFile ? String(row.index + 1) : row.modelData.number || ""
                        color: T.soft
                        font.family: T.mono
                        size: 11
                    }
                    LabelText {
                        width: 20
                        size: 13
                        horizontalAlignment: Text.AlignHCenter
                        text: row.mark === "@" ? "" : row.mark
                        font.family: T.mono
                        color: row.mark === "-" ? T.red : T.green
                    }
                }
                LabelText {
                    id: sourceText
                    objectName: "sourceLine" + row.index
                    x: panel.sourceFile ? 65 : 109
                    y: 2
                    width: panel.wrap ? Math.max(50, code.width - x - 12) : implicitWidth
                    textFormat: row.mark === "@" || row.value.length > 4096 ? Text.PlainText : Text.RichText
                    font.family: T.mono
                    size: 13
                    wrapMode: panel.wrap ? Text.Wrap : Text.NoWrap
                    text: textFormat === Text.PlainText ? row.value : panel.shell.desk.highlight(row.value, panel.path)
                    color: row.mark === "@" ? "#637da3" : T.body
                    onImplicitWidthChanged: if (!panel.wrap) code.measuredWidth = Math.max(code.measuredWidth, implicitWidth + x + 20)
                    onWidthChanged: if (!panel.wrap) code.measuredWidth = Math.max(code.measuredWidth, width + x + 20)
                }
                TapHandler { onDoubleTapped: panel.shell.desk.copy(row.value) }
            }
        }
    }
}
