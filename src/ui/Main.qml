pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Dialogs
import "components"
import "dialogs"
import "pages"
import "pages/chat"
import "pages/files"
import "shell"
import "themes"

ApplicationWindow {
    id: root
    required property var desk
    required property var language
    readonly property var current: desk.current
    readonly property var files: desk.workspaceFiles
    readonly property bool hasWorkspace: !!current.id
    readonly property bool canStopGeneration: hasWorkspace && current.busy && !current.stopping
    property string page: "chat"
    property string previewPath: ""
    property var sessionDiff: ({})
    readonly property var preview: sessionDiff.path ? sessionDiff : files.preview
    readonly property bool narrow: width < 950
    readonly property bool compact: width < 1110
    property bool sideOpen: !narrow
    property bool filesOpen: !compact
    property int sideWidth: 272
    property int filesWidth: 322
    readonly property bool modalOpen: dialogs.visible || picker.visible || menu.visible
    readonly property bool overlayOpen: narrow && sideOpen || compact && filesOpen
    property bool quitting: false
    // A second launch must not change the target of an open permission dialog.
    property url requestedFolder
    function applyRequest() {
        if (!modalOpen && !quitting && requestedFolder.toString().length) {
            desk.openWorkspace(requestedFolder)
            requestedFolder = ""
        }
    }
    onRequestedFolderChanged: Qt.callLater(applyRequest)
    onModalOpenChanged: if (!modalOpen) Qt.callLater(applyRequest)
    title: hasWorkspace ? qsTr("%1 — Relay").arg(current.title) : "Relay"
    color: "white"
    width: Math.max(minimumWidth, Math.min(1400, Screen.desktopAvailableWidth - 64))
    height: Math.max(minimumHeight, Math.min(900, Screen.desktopAvailableHeight - 84))
    minimumWidth: 740
    minimumHeight: 548
    visible: true

    function choices(anchor, items, callback, menuWidth) {
        const session = current.id
        menu.show(anchor, items, key => {
            if (current.id === session)
                callback(key)
        }, menuWidth)
    }
    function dialog(which) { dialogs.show(which) }
    function settings() { dialog("settings") }
    function openFolder() { picker.open() }
    function toggleFiles() {
        filesOpen = !filesOpen
        if (narrow && filesOpen)
            sideOpen = false
    }
    function toggleSide() {
        sideOpen = !sideOpen
        if (narrow && sideOpen)
            filesOpen = false
    }
    function closeOverlays() {
        if (narrow)
            sideOpen = false
        if (compact)
            filesOpen = false
    }
    function openFile(path) {
        sessionDiff = ({})
        previewPath = path
        files.inspect(path)
        page = "preview"
        closeOverlays()
    }
    function openChange(path) {
        const patch = desk.sessionPreview(path)
        if (!patch.path)
            return
        files.inspect("")
        sessionDiff = patch
        previewPath = path
        page = "preview"
        closeOverlays()
    }
    function closePreview() {
        previewPath = ""
        sessionDiff = ({})
        page = "chat"
        files.inspect("")
    }
    function newSession() {
        desk.newSession(current.workspace, current.agent)
    }
    function switchSession(direction) {
        const sessions = desk.currentSessions
        const pos = sessions.findIndex(row => row.id === current.id)
        if (sessions.length > 1)
            desk.select(sessions[(pos + direction + sessions.length) % sessions.length].id)
    }
    signal editorFocusRequested()
    signal referenceRequested(string path)
    function focusEditor() {
        closeOverlays()
        if (previewPath)
            closePreview()
        editorFocusRequested()
    }
    function attach(path) {
        focusEditor()
        referenceRequested(path)
    }
    function selectAgent(anchor, workspace) {
        const items = ["Codex", "Pi", "ACP"].map(name => ({
            key: name, icon: T.agentIcon(name), label: name,
            hint: desk.profiles.get(name).available ? qsTr("Local program found") : qsTr("Configure in Settings")
        }))
        choices(anchor, items, agent => desk.newSession(workspace, agent))
    }
    function toast(message) {
        toastLabel.text = Qt.binding(message)
        toastTimer.restart()
    }
    function dismissOrStop() {
        if (overlayOpen)
            closeOverlays()
        else if (page !== "chat")
            closePreview()
        else if (canStopGeneration)
            desk.stop()
    }
    function finish() {
        quitting = true
        desk.stopAll()
        if (!desk.anyRunning)
            close()
    }
    onClosing: close => {
        if (desk.anyRunning) {
            close.accepted = false
            if (quitting)
                root.toast(() => qsTr("Relay will quit when tasks have stopped and conversations are saved."))
            else if (dialogs.page !== "quit")
                dialog("quit")
        } else if (!desk.prepareClose()) {
            close.accepted = false
            quitting = false
        }
    }
    onNarrowChanged: sideOpen = !narrow
    onCompactChanged: filesOpen = !compact
    property string inactivePath: ""
    onActiveChanged: {
        if (!active) {
            inactivePath = !hasWorkspace || modalOpen ? "" : current.path
            return
        }
        if (inactivePath && current.path === inactivePath && !modalOpen)
            files.refresh()
        inactivePath = ""
    }
    Connections {
        target: root.desk
        function onSelected() {
            if (menu.visible)
                menu.close()
            root.focusEditor()
        }
        function onChangesChanged() {
            if (root.sessionDiff.path && !root.desk.parsing) {
                root.sessionDiff = root.desk.sessionPreview(root.previewPath)
                if (!root.sessionDiff.path)
                    root.closePreview()
            }
        }
        function onNotice() { root.toast(() => root.desk.noticeText) }
        function onNavigationChanged() {
            if (root.quitting && !root.desk.anyRunning)
                Qt.callLater(root.close)
        }
    }
    Connections {
        target: root.language
        function onChanged() { if (menu.visible) menu.close() }
    }
    FolderDialog {
        id: picker
        objectName: "folderPicker"
        title: qsTr("Open folder")
        options: FolderDialog.DontUseNativeDialog
        onAccepted: root.desk.openWorkspace(selectedFolder)
    }
    // Opening the help dialog disables activation, but keeps its list of available keys.
    component CommandShortcut: Shortcut {
        required property string label
        property bool available: root.hasWorkspace
        enabled: available && !root.modalOpen
    }
    readonly property bool multipleSessions: hasWorkspace && desk.currentSessions.length > 1
    Shortcut { sequence: "Ctrl+T"; enabled: root.hasWorkspace && !root.modalOpen; onActivated: root.newSession() }
    readonly property list<CommandShortcut> shortcuts: [
        CommandShortcut { sequence: "Ctrl+O"; label: qsTr("Open folder"); available: true; onActivated: root.openFolder() },
        CommandShortcut { sequence: "Ctrl+,"; label: qsTr("Settings"); available: true; onActivated: root.settings() },
        CommandShortcut { sequence: "Ctrl+/"; label: qsTr("Keyboard shortcuts"); available: true; onActivated: root.dialog("shortcuts") },
        CommandShortcut { sequence: "Ctrl+N"; label: qsTr("New session"); onActivated: root.newSession() },
        CommandShortcut { sequence: "Ctrl+K"; label: qsTr("History"); onActivated: root.dialog("history") },
        CommandShortcut { sequence: "Ctrl+Tab"; label: qsTr("Next session"); available: root.multipleSessions; onActivated: root.switchSession(1) },
        CommandShortcut { sequence: "Ctrl+Shift+Tab"; label: qsTr("Previous session"); available: root.multipleSessions; onActivated: root.switchSession(-1) },
        CommandShortcut {
            id: closeShortcut
            sequence: "Ctrl+W"
            readonly property var action: {
                if (!root.hasWorkspace)
                    return null
                if (root.page === "preview")
                    return {label: qsTr("Close preview"), run: root.closePreview}
                if (root.multipleSessions && !root.current.busy)
                    return {label: qsTr("Archive session"), run: () => root.desk.archive()}
                return null
            }
            label: action ? action.label : ""
            available: !!action
            onActivated: closeShortcut.action.run()
        },
        CommandShortcut { sequence: "Ctrl+B"; label: qsTr("Toggle sidebar"); onActivated: root.toggleSide() },
        CommandShortcut { sequence: "Ctrl+Shift+D"; label: qsTr("Toggle file panel"); onActivated: root.toggleFiles() },
        CommandShortcut { sequence: "Ctrl+L"; label: qsTr("Focus message box"); onActivated: root.focusEditor() },
        CommandShortcut { sequence: "F5"; label: qsTr("Refresh files"); onActivated: root.files.refresh() },
        CommandShortcut {
            sequence: "Escape"
            label: qsTr("Dismiss panel or stop generation")
            available: root.hasWorkspace && (root.overlayOpen || root.page !== "chat" || root.canStopGeneration)
            onActivated: root.dismissOrStop()
        }
    ]

    Loader {
        anchors.fill: parent
        focus: true
        sourceComponent: root.hasWorkspace ? workspace : welcome
    }
    Component { id: welcome; WelcomePage { shell: root } }
    Component {
        id: workspace
        Item {
            ColumnLayout {
                anchors.fill: parent
                anchors.leftMargin: root.sideOpen && !root.narrow ? side.width : 0
                anchors.rightMargin: root.filesOpen && !root.compact ? filePanel.width : 0
                spacing: 0
                WorkspaceHeader { shell: root; Layout.fillWidth: true }
                StackLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    currentIndex: root.page === "preview" ? 1 : 0
                    Chat { shell: root }
                    Inspector { shell: root }
                }
            }
            Rectangle {
                anchors.fill: parent
                visible: root.overlayOpen
                color: "#27000000"
                z: 2
                MouseArea { anchors.fill: parent; onClicked: root.closeOverlays() }
            }
            Sidebar {
                id: side
                objectName: "sidebar"
                shell: root
                visible: root.sideOpen
                width: Math.min(root.sideWidth, Math.max(236, root.width * 0.26))
                height: parent.height
                z: root.narrow ? 3 : 1
            }
            FilesPane {
                id: filePanel
                objectName: "filesPane"
                shell: root
                visible: root.filesOpen
                anchors.right: parent.right
                width: root.compact ? Math.max(325, root.filesWidth) : Math.min(root.filesWidth, root.width * 0.29)
                height: parent.height
                z: root.compact ? 3 : 1
            }
            MouseArea {
                x: side.width - 3
                width: 6
                z: 4
                height: parent.height
                visible: side.visible && !root.narrow
                cursorShape: Qt.SplitHCursor
                onPositionChanged: mouse => { if (pressed) root.sideWidth = Math.max(218, Math.min(390, x + mouse.x)) }
                onDoubleClicked: root.sideWidth = 272
            }
            MouseArea {
                x: filePanel.x - 3
                width: 6
                z: 4
                height: parent.height
                visible: filePanel.visible && !root.compact
                cursorShape: Qt.SplitHCursor
                onPositionChanged: mouse => { if (pressed) root.filesWidth = Math.max(264, Math.min(530, root.width - x - mouse.x)) }
                onDoubleClicked: root.filesWidth = 322
            }
        }
    }
    WorkbenchDialogs { id: dialogs; shell: root }
    ChoiceMenu { id: menu }
    Rectangle {
        parent: Overlay.overlay
        z: 20
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: 18
        width: Math.min(Math.max(100, toastLabel.implicitWidth + 32), root.width - 80, 660)
        height: Math.min(parent.height / 3, toastLabel.implicitHeight + 19)
        color: T.ink
        visible: toastTimer.running
        radius: 9
        LabelText {
            id: toastLabel
            objectName: "toastLabel"
            anchors.centerIn: parent
            width: parent.width - 32
            height: parent.height - 12
            wrapMode: Text.Wrap
            elide: Text.ElideRight
            size: 13
            color: "white"
            horizontalAlignment: Text.AlignHCenter
        }
        Timer { id: toastTimer; interval: 3500 }
    }
}
