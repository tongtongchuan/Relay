pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

Rectangle {
    id: bar
    required property var shell
    readonly property var desk: shell.desk
    readonly property var current: shell.current
    property bool searching: false
    property var collapsed: ({})
    readonly property string filterText: searchField.text.toLowerCase().trim()
    readonly property var entries: rows()
    color: T.surface

    function rows() {
        const result = []
        const folders = desk.workspaces
        const names = new Map()
        for (const folder of folders)
            names.set(folder.name, (names.get(folder.name) || 0) + 1)
        for (const folder of folders) {
            const label = names.get(folder.name) > 1 ? folder.path : folder.name
            let sessions = folder.sessions
            if (filterText && !label.toLowerCase().includes(filterText)) {
                sessions = sessions.filter(s => (s.title + " " + s.agent).toLowerCase().includes(filterText))
                if (!sessions.length)
                    continue
            }
            result.push({folder, label})
            if (!collapsed[folder.id] || filterText)
                result.push(...sessions)
        }
        return result
    }
    function toggle(id) {
        const copy = Object.assign({}, collapsed)
        copy[id] = !copy[id]
        collapsed = copy
    }
    function revealSelection() {
        if (collapsed[current.workspace])
            toggle(current.workspace)
        clearFilter()
        Qt.callLater(list.showSelection)
    }
    Connections {
        target: bar.desk
        function onSelected() { bar.revealSelection() }
    }
    function clearFilter() {
        searching = false
        searchField.clear()
    }
    component Nav: ActionButton {
        width: parent.width
        height: 33
        size: 14
        iconSize: 16
        iconColor: T.muted
        alignLeft: true
    }
    ColumnLayout {
        anchors.fill: parent
        anchors.rightMargin: 1
        spacing: 0
        RowLayout {
            Layout.preferredHeight: T.header
            Layout.leftMargin: 16
            Layout.rightMargin: 10
            spacing: 8
            Image {
                source: "qrc:/assets/relay.svg"
                sourceSize: Qt.size(64, 64)
                Layout.preferredWidth: 22
                Layout.preferredHeight: 22
                smooth: true
            }
            LabelText { text: "Relay"; strong: true; size: 16; Layout.fillWidth: true }
            ActionButton {
                objectName: "toggleSide"
                glyph: "panel-left"
                tip: qsTr("Hide sidebar  %1").arg(T.ctrl + "+B")
                onClicked: bar.shell.toggleSide()
            }
        }
        Column {
            Layout.fillWidth: true
            Layout.leftMargin: 9
            Layout.rightMargin: 9
            Layout.topMargin: 7
            Layout.bottomMargin: 11
            spacing: 1
            Nav {
                objectName: "newSession"
                glyph: "square-pen"
                text: qsTr("New session")
                tip: T.ctrl + "+N"
                onClicked: bar.shell.newSession()
            }
            Nav {
                objectName: "history"
                glyph: "history"
                text: qsTr("History")
                tip: T.ctrl + "+K"
                onClicked: bar.shell.dialog("history")
            }
        }
        Rectangle { color: T.line; Layout.fillWidth: true; implicitHeight: 1 }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 17
            Layout.rightMargin: 9
            Layout.preferredHeight: 41
            LabelText {
                Layout.fillWidth: true
                text: qsTr("Workspaces")
                size: 12
                color: T.muted
            }
            ActionButton {
                objectName: "filterSessions"
                implicitHeight: 25
                glyph: "search"
                iconSize: 14
                tip: qsTr("Filter sessions")
                onClicked: {
                    if (bar.searching)
                        bar.clearFilter()
                    else {
                        bar.searching = true
                        searchField.forceActiveFocus()
                    }
                }
            }
        }
        Field {
            id: searchField
            visible: bar.searching
            Layout.fillWidth: true
            Layout.leftMargin: 10
            Layout.rightMargin: 10
            Layout.bottomMargin: 6
            rightPadding: 32
            objectName: "sessionFilter"
            placeholderText: qsTr("Filter sessions")
            Keys.onShortcutOverride: event => { if (event.key === Qt.Key_Escape) event.accepted = true }
            Keys.onEscapePressed: bar.clearFilter()
            ActionButton {
                anchors.verticalCenter: parent.verticalCenter
                anchors.right: parent.right
                anchors.rightMargin: 4
                implicitHeight: 25
                glyph: "x"
                tip: qsTr("Clear filter")
                onClicked: bar.clearFilter()
            }
        }
        ListView {
            id: list
            objectName: "sessionList"
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            currentIndex: -1
            function selectionIndex() {
                return model ? model.findIndex(item => item.workspace && item.id === bar.current.id) : -1
            }
            // Replacing the array resets the view, even on a background update.
            function refresh() {
                const top = contentY - originY
                const previous = selectionIndex()
                const item = previous >= 0 ? itemAtIndex(previous) : null
                // Follow reordering within a folder only while the selection is in view.
                const follow = item && count === bar.entries.length
                    && item.y < contentY + height && item.y + item.height > contentY
                model = bar.entries
                forceLayout()
                contentY = originY + Math.max(0, Math.min(top, contentHeight - height))
                if (follow && previous !== selectionIndex())
                    showSelection()
            }
            function showSelection() {
                const index = selectionIndex()
                if (index >= 0)
                    positionViewAtIndex(index, ListView.Contain)
            }
            onHeightChanged: if (height > 0 && !bar.searching) showSelection()
            onVisibleChanged: if (visible) showSelection()
            Component.onCompleted: {
                refresh()
                Qt.callLater(showSelection)
            }
            Connections {
                target: bar
                function onEntriesChanged() { list.refresh() }
                function onFilterTextChanged() { list.positionViewAtBeginning() }
            }
            ScrollBar.vertical: ScrollBar { width: 6 }
            LabelText {
                visible: !list.count
                anchors.horizontalCenter: parent.horizontalCenter
                color: T.muted
                size: 13
                text: qsTr("No matching sessions")
            }
            delegate: Loader {
                id: entry
                required property var modelData
                width: list.width
                // Equal row heights keep the scroll offset exact across mixed folder sizes.
                height: 36
                sourceComponent: modelData.folder ? folder : session
                Component {
                    id: folder
                    WorkspaceItem {
                        row: entry.modelData.folder
                        label: entry.modelData.label
                        selected: row.id === bar.current.workspace
                        filtering: !!bar.filterText
                        collapsed: !filtering && !!bar.collapsed[row.id]
                        onToggle: bar.toggle(row.id)
                        onCreate: anchor => bar.shell.selectAgent(anchor, row.id)
                    }
                }
                Component {
                    id: session
                    SessionItem {
                        row: entry.modelData
                        selected: row.id === bar.current.id
                        onClicked: {
                            if (selected) {
                                bar.revealSelection()
                                bar.shell.focusEditor()
                            } else {
                                bar.desk.select(row.id)
                            }
                        }
                    }
                }
            }
        }
        Rectangle { color: T.line; Layout.fillWidth: true; implicitHeight: 1 }
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 7
            Layout.rightMargin: 9
            Layout.preferredHeight: 46
            spacing: 1
            ActionButton {
                objectName: "openFolder"
                glyph: "folder-plus"
                iconColor: T.muted
                text: qsTr("Open folder")
                tip: T.ctrl + "+O"
                onClicked: bar.shell.openFolder()
            }
            Item { Layout.fillWidth: true }
            ActionButton { glyph: "keyboard"; tip: qsTr("Shortcuts"); onClicked: bar.shell.dialog("shortcuts") }
            ActionButton {
                objectName: "settings"
                glyph: "settings"
                tip: qsTr("Settings")
                onClicked: bar.shell.settings()
            }
        }
    }
    Rectangle { anchors.right: parent.right; height: parent.height; width: 1; color: T.line }
}
