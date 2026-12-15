pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

Rectangle {
    id: pane
    required property var shell
    readonly property var files: shell.files
    readonly property var tree: shell.desk.fileTree
    readonly property string folder: shell.current.path || ""
    property bool filtering: false
    color: T.surface

    function open(row, path, directory) {
        if (directory)
            tree.toggle(row)
        else
            shell.openFile(path)
    }
    function hideFilter() {
        filtering = false
        filterInput.clear()
    }
    function options(anchor) {
        shell.choices(anchor, [
            {key: "expand", label: qsTr("Expand all"), icon: "list-tree"},
            {key: "collapse", label: qsTr("Collapse all"), icon: "list-collapse"}
        ], key => key === "expand" ? tree.expandAll() : tree.collapseAll())
    }
    onFolderChanged: hideFilter()
    Binding { target: pane.tree; property: "filter"; value: filterInput.text }

    ColumnLayout {
        anchors.fill: parent
        anchors.leftMargin: 1
        spacing: 0
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 15
            Layout.rightMargin: 8
            Layout.preferredHeight: T.header
            spacing: 1
            LabelText {
                Layout.fillWidth: true
                text: qsTr("Files")
                strong: true
                size: 14
            }
            ActionButton {
                objectName: "filterFiles"
                glyph: "search"
                iconSize: 14
                selected: pane.filtering
                tip: qsTr("Filter files")
                onClicked: {
                    if (pane.filtering)
                        pane.hideFilter()
                    else {
                        pane.filtering = true
                        filterInput.forceActiveFocus()
                    }
                }
            }
            ActionButton {
                objectName: "refreshFiles"
                enabled: !pane.files.busy
                tip: qsTr("Refresh files")
                glyph: pane.files.busy ? "loader-circle" : "refresh-cw"
                iconSize: 14
                onClicked: pane.files.refresh()
            }
            ActionButton {
                glyph: "ellipsis"
                tip: qsTr("File options")
                onClicked: pane.options(this)
            }
            ActionButton {
                glyph: "panel-right"
                tip: qsTr("Hide file panel")
                onClicked: pane.shell.toggleFiles()
            }
        }
        Rectangle { color: T.line; implicitHeight: 1; Layout.fillWidth: true; Layout.bottomMargin: 8 }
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
            placeholderText: qsTr("Filter paths")
            Keys.onShortcutOverride: event => { if (event.key === Qt.Key_Escape) event.accepted = true }
            Keys.onEscapePressed: pane.hideFilter()
            ActionButton {
                anchors.verticalCenter: parent.verticalCenter
                anchors.right: parent.right
                tip: qsTr("Clear filter")
                implicitHeight: 26
                glyph: "x"
                onClicked: pane.hideFilter()
            }
        }
        LabelText {
            objectName: "filesError"
            Layout.fillWidth: true
            Layout.leftMargin: 15
            Layout.rightMargin: 12
            Layout.bottomMargin: 7
            text: pane.files.error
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
                visible: list.count === 0 && !pane.files.error
                wrapMode: Text.Wrap
                text: pane.files.busy ? qsTr("Reading workspace…") : filterInput.text ? qsTr("No matching files")
                    : qsTr("Empty folder")
                color: T.muted
                size: 13
            }
        }
    }
    Rectangle { width: 1; height: parent.height; color: T.line }
}
