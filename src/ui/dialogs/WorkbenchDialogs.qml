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
        history: qsTr("History"), settings: qsTr("Settings"), shortcuts: qsTr("Keyboard shortcuts"),
        workspace: qsTr("New workspace"), rename: qsTr("Rename workspace"), model: qsTr("Set model"),
        worktree: qsTr("New Git worktree"), commit: qsTr("Commit changes"),
        permission: qsTr("Confirm access"), quit: qsTr("Quit Relay")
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
            ActionButton { glyph: "x"; implicitHeight: 27; tip: qsTr("Close"); onClicked: dialog.close() }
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
                placeholderText: form.model ? qsTr("Model ID, or leave blank for the default") : qsTr("Workspace name")
                onAccepted: if (form.model || text.trim()) form.save()
            }
            LabelText {
                Layout.fillWidth: true
                color: T.muted
                wrapMode: Text.Wrap
                size: 13
                text: form.model ? qsTr("Enter a model ID supported by %1. It will apply on the next turn.").arg(dialog.current.agent) : dialog.current.path
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: 6
                Item { Layout.fillWidth: true }
                ActionButton { text: qsTr("Cancel"); onClicked: dialog.close() }
                ActionButton {
                    variant: "primary"
                    objectName: "saveName"
                    text: qsTr("Save")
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
                text: confirm.quit ? qsTr("Agents or local commands are still running. Quitting stops these tasks and keeps your messages.")
                    : dialog.current.agent === "Pi"
                    ? qsTr("Pi can use local tools and extensions to run commands, access the network, and change files outside the project. Some actions may run without approval. Relay provides no system sandbox. Only continue if you trust the project and program.")
                    : qsTr("The external ACP program manages file, command, and network access. It may change files outside this project without asking for approval. Only continue if you trust the project and program.")
            }
            RowLayout {
                Layout.fillWidth: true
                Item { Layout.fillWidth: true }
                ActionButton { text: qsTr("Cancel"); onClicked: dialog.close() }
                ActionButton {
                    objectName: "confirm"
                    enabled: confirm.quit || dialog.sameSession
                    variant: "primary"
                    implicitHeight: 34
                    text: confirm.quit ? qsTr("Stop and quit") : qsTr("Allow for this session")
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
                objectName: "shortcutList"
                model: {
                    const common = [
                        [qsTr("Add project"), T.ctrl + "+O"],
                        [qsTr("Settings"), T.ctrl + "+,"],
                        [qsTr("Keyboard shortcuts"), T.ctrl + "+/"]
                    ]
                    if (!dialog.shell.hasWorkspace)
                        return common
                    return common.concat([
                        [qsTr("New workspace"), T.ctrl + "+N"], [qsTr("History"), T.ctrl + "+K"],
                        [qsTr("New tab with the same agent"), T.ctrl + "+T"], [qsTr("Switch agent"), T.ctrl + "+Tab"],
                        [qsTr("Close tab"), T.ctrl + "+W"], [qsTr("Toggle sidebar"), T.ctrl + "+B"],
                        [qsTr("Toggle file panel"), T.ctrl + "+Shift+D"], [qsTr("Focus message box"), T.ctrl + "+L"],
                        [qsTr("Run command"), T.ctrl + "+`"], [qsTr("Send / New line"), "Enter / Shift+Enter"],
                        [qsTr("Refresh files and changes"), "F5"], [qsTr("Dismiss panel or stop generation"), "Esc"]
                    ])
                }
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
