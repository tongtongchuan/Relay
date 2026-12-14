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
    readonly property bool byProject: shell.groupByProject
    property bool searching: false
    property var collapsed: ({})
    color: T.surface

    function projectPicker(anchor) {
        const entries = desk.projects.map(project => ({
            key: project.id, icon: "folder",
            label: project.name, hint: project.path,
            checked: current.project === project.id
        }))
        entries.push({divider: true}, {key: "open", label: qsTr("Add local project"), icon: "folder-plus"})
        shell.choices(anchor, entries, id => {
            if (id === "open") {
                shell.openFolder()
                return
            }
            const found = desk.workspaces.find(w => w.project === id)
            if (found)
                desk.select(found.target)
            else
                desk.newWorkspace(id)
        }, 278)
    }
    function rows() {
        const q = searchField.text.toLowerCase().trim()
        const groups = []
        const data = desk.workspaces.filter(w => !q || (w.title + " " + w.name + " " + w.agent).toLowerCase().includes(q))
        function group(key, title, glyph, tone, entries) {
            if (entries.length === 0)
                return
            groups.push({section: true, key, title, glyph, tone, extra: groups.length > 0 && !groups[groups.length-1].section})
            if (!collapsed[key] || q)
                groups.push(...entries)
        }
        group("pinned", qsTr("Pinned"), "pin", T.muted, data.filter(w => w.pinned))
        groups.push({section: true, key: "all", title: qsTr("Workspaces")})
        const rest = data.filter(w => !w.pinned)
        if (byProject) {
            for (const project of desk.projects)
                group("p" + project.id, project.name, "folder", T.muted, rest.filter(w => w.project === project.id))
        } else {
            group("waiting", qsTr("Needs approval"), "circle-alert", T.amber, rest.filter(w => w.waiting))
            group("review", qsTr("Ready to review"), "circle-check", T.green, rest.filter(w => !w.waiting && !w.busy && w.status === "review"))
            group("open", qsTr("In progress"), "circle-dot", T.blue, rest.filter(w => !w.waiting && (w.busy || w.status === "open")))
            group("done", qsTr("Done"), "circle-check", T.muted, rest.filter(w => !w.waiting && !w.busy && w.status === "done"))
        }
        if (data.length === 0)
            groups.push({section: true, key: "empty", title: qsTr("No matching workspaces")})
        return groups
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
                tip: qsTr("Hide sidebar") + "  " + T.ctrl + "+B"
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
                objectName: "newWorkspace"
                glyph: "plus"
                text: qsTr("New workspace")
                tip: T.ctrl + "+N"
                onClicked: bar.shell.dialog("workspace")
            }
            Nav {
                objectName: "history"
                glyph: "history"
                text: qsTr("History")
                tip: T.ctrl + "+K"
                onClicked: bar.shell.dialog("history")
            }
            Nav {
                objectName: "projects"
                glyph: "folders"
                text: qsTr("Projects")
                onClicked: bar.projectPicker(this)
            }
        }
        Rectangle { color: T.line; Layout.fillWidth: true; implicitHeight: 1 }
        Field {
            id: searchField
            visible: bar.searching
            Layout.fillWidth: true
            Layout.margins: 10
            rightPadding: 32
            placeholderText: qsTr("Filter workspaces")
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
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: bar.rows()
            ScrollBar.vertical: ScrollBar { width: 6 }
            delegate: Loader {
                id: entry
                required property var modelData
                readonly property bool all: modelData.key === "all"
                readonly property bool small: all || modelData.key === "pinned" || modelData.key === "empty"
                width: list.width
                sourceComponent: modelData.section ? section : workspace
                Component {
                    id: workspace
                    WorkspaceItem {
                        row: entry.modelData
                        selected: row.workspace === bar.current.workspace
                        onClicked: bar.desk.select(row.target)
                    }
                }
                Component {
                    id: section
                    Item {
                        implicitHeight: entry.all ? 46 : entry.modelData.extra ? 45 : 35
                        RowLayout {
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            anchors.leftMargin: 9
                            anchors.rightMargin: 3
                            height: 31
                            spacing: 8
                            Glyph {
                                visible: !entry.small
                                color: entry.modelData.tone || T.muted
                                name: entry.modelData.glyph || ""
                                size: 17
                            }
                            LabelText {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                color: T.muted
                                size: entry.small ? 12 : 14
                                text: entry.modelData.title
                            }
                            ActionButton {
                                visible: entry.all
                                implicitHeight: 25
                                glyph: "search"
                                iconSize: 13
                                tip: qsTr("Filter workspaces")
                                onClicked: {
                                    if (bar.searching)
                                        bar.clearFilter()
                                    else {
                                        bar.searching = true
                                        searchField.forceActiveFocus()
                                    }
                                }
                            }
                            ActionButton {
                                visible: entry.all
                                implicitHeight: 25
                                glyph: "sliders-horizontal"
                                iconSize: 13
                                tip: qsTr("Group workspaces")
                                onClicked: bar.shell.choices(this, [
                                    {key: "status", label: qsTr("Group by status"), icon: "circle-dot", checked: !bar.byProject},
                                    {key: "project", label: qsTr("Group by project"), icon: "folder", checked: bar.byProject}
                                ], key => bar.shell.groupByProject = (key === "project"))
                            }
                            Glyph {
                                visible: fold.visible && (fold.hovered || !!bar.collapsed[entry.modelData.key])
                                name: bar.collapsed[entry.modelData.key] ? "chevron-right" : "chevron-down"
                                size: 13
                            }
                        }
                        AbstractButton {
                            id: fold
                            visible: !entry.all && entry.modelData.key !== "empty"
                            width: parent.width
                            height: 31
                            anchors.bottom: parent.bottom
                            hoverEnabled: true
                            background: Item {}
                            Accessible.name: entry.modelData.title
                            onClicked: {
                                const state = Object.assign({}, bar.collapsed)
                                const key = entry.modelData.key
                                state[key] = !state[key]
                                bar.collapsed = state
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
                objectName: "openProject"
                glyph: "folder-plus"
                iconColor: T.muted
                text: qsTr("Add project")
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
