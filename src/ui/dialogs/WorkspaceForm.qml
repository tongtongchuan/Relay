pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

ColumnLayout {
    id: form
    required property var dialog
    function focusInitial() { title.forceActiveFocus() }
    readonly property var desk: dialog.shell.desk
    property int project: desk.current.project
    property string agent: desk.current.agent
    readonly property var selected: desk.projects.find(p => p.id === project) || ({})
    spacing: 11
    function create() {
        dialog.close()
        desk.newWorkspace(project, agent, title.text, reuse.checked)
    }
    LabelText { text: qsTr("Projects"); size: 13; color: T.muted }
    RowLayout {
        Layout.fillWidth: true
        ActionButton {
            Layout.fillWidth: true
            variant: "outline"
            implicitHeight: 35
            glyph: "folder"
            arrow: true
            text: form.selected.name?.length > 31 ? form.selected.name.slice(0, 30) + "…" : form.selected.name || ""
            onClicked: {
                const items = form.desk.projects.map(p => ({
                    key: p.id, label: p.name, icon: "folder",
                    hint: p.path, checked: p.id === form.project
                }))
                form.dialog.shell.choices(this, items, key => form.project = key, 340)
            }
        }
        ActionButton {
            glyph: "folder-plus"
            text: qsTr("Add project")
            onClicked: { form.dialog.close(); form.dialog.shell.openFolder() }
        }
    }
    CheckBox {
        id: reuse
        visible: form.project === form.desk.current.project && !!form.desk.current.directory
        text: qsTr("Use current Git worktree")
        checked: visible
        font.family: T.sans
        font.pixelSize: 13
        padding: 0
    }
    LabelText {
        Layout.fillWidth: true
        color: T.muted
        elide: Text.ElideMiddle
        size: 12
        text: reuse.visible && reuse.checked ? form.desk.current.path : form.selected.path || ""
    }
    LabelText { text: qsTr("Agent"); size: 13; color: T.muted }
    RowLayout {
        Layout.fillWidth: true
        Repeater {
            model: ["Codex", "Pi", "ACP"]
            delegate: ActionButton {
                required property string modelData
                Layout.fillWidth: true
                glyph: T.agentIcon(modelData)
                text: modelData
                variant: form.agent === modelData ? "primary" : "outline"
                onClicked: form.agent = modelData
            }
        }
    }
    LabelText { text: qsTr("Workspace name"); size: 13; color: T.muted }
    Field {
        id: title
        objectName: "workspaceName"
        Layout.fillWidth: true
        maximumLength: 96
        placeholderText: qsTr("Leave blank to use your first message")
        onAccepted: form.create()
    }
    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 6
        ActionButton {
            visible: form.project === form.desk.current.project && form.dialog.shell.hasGit
            glyph: "git-branch-plus"
            text: qsTr("New Git worktree")
            onClicked: form.dialog.show("worktree")
        }
        Item { Layout.fillWidth: true }
        ActionButton { text: qsTr("Cancel"); onClicked: form.dialog.close() }
        ActionButton {
            objectName: "createWorkspace"
            variant: "primary"
            implicitHeight: 34
            text: qsTr("Create")
            onClicked: form.create()
        }
    }
}
