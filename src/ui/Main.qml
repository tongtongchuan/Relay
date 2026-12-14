pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Dialogs
import "components"
import "dialogs"
import "pages"
import "pages/chat"
import "pages/review"
import "shell"
import "themes"

ApplicationWindow {
    id: root
    required property var desk
    required property var language
    readonly property var current: desk.current
    readonly property var repo: desk.repository
    readonly property bool hasWorkspace: !!current.id
    readonly property bool canStopGeneration: hasWorkspace && current.busy && !current.stopping
    readonly property bool hasGit: repo.isGit
    readonly property var changes: hasGit ? repo.changes : desk.changes
    property string page: "chat"
    readonly property bool canOpenCommand: hasWorkspace && page !== "command"
    property string previewPath: ""
    property string previewMode: ""
    property var sessionDiff: ({})
    readonly property var preview: sessionDiff.path ? sessionDiff : repo.preview
    property int previousWorkspace: 0
    readonly property bool narrow: width < 950
    readonly property bool compact: width < 1110
    property bool sideOpen: !narrow
    property bool reviewOpen: !compact
    property bool groupByProject: false
    property int sideWidth: 272
    property int reviewWidth: 322
    readonly property bool modalOpen: dialogs.visible || picker.visible || menu.visible
    readonly property bool overlayOpen: narrow && sideOpen || compact && reviewOpen
    property bool quitting: false
    // A second launch must not change the target of an open permission or Git dialog.
    property url requestedProject
    function applyRequest() {
        if (!modalOpen && !quitting && requestedProject.toString().length) {
            desk.openProject(requestedProject)
            requestedProject = ""
        }
    }
    onRequestedProjectChanged: Qt.callLater(applyRequest)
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
    function toggleReview() {
        reviewOpen = !reviewOpen
        if (narrow && reviewOpen)
            sideOpen = false
    }
    function toggleSide() {
        sideOpen = !sideOpen
        if (narrow && sideOpen)
            reviewOpen = false
    }
    function closeOverlays() {
        if (narrow)
            sideOpen = false
        if (compact)
            reviewOpen = false
    }
    function inspector(path, mode) {
        previewPath = path
        previewMode = mode
        sessionDiff = ({})
        if (mode === "agent" || (!hasGit && mode !== "file")) {
            sessionDiff = desk.sessionPreview(path)
            if (!sessionDiff.path)
                return
        } else {
            repo.inspect(path, mode)
        }
        page = "preview"
        closeOverlays()
    }
    function closePreview() {
        previewPath = ""
        previewMode = ""
        sessionDiff = ({})
        if (page === "preview")
            page = "chat"
        repo.inspect("", "")
    }
    function switchTab(direction) {
        const tabs = desk.tabs
        const pos = tabs.findIndex(row => row.id === current.id)
        if (tabs.length > 1)
            desk.select(tabs[(pos + direction + tabs.length) % tabs.length].id)
        page = "chat"
    }
    signal editorFocusRequested()
    signal referenceRequested(string path)
    function focusEditor() {
        closeOverlays()
        page = "chat"
        editorFocusRequested()
    }
    function attach(path) {
        focusEditor()
        referenceRequested(path)
    }
    function selectAgent(anchor) {
        const items = ["Codex", "Pi", "ACP"].map(name => ({
            key: name, icon: T.agentIcon(name), label: name,
            hint: desk.profiles.get(name).available ? qsTr("Local program found") : qsTr("Configure in Settings")
        }))
        if (canOpenCommand)
            items.push({divider: true}, {key: "command", icon: "square-terminal", label: qsTr("Open command panel")})
        choices(anchor, items, key => {
            if (key === "command")
                page = "command"
            else
                desk.addTab(key)
        })
    }
    function toast(message) {
        toastLabel.text = Qt.binding(message)
        toastTimer.restart()
    }
    function dismissOrStop() {
        if (overlayOpen)
            closeOverlays()
        else if (page !== "chat")
            page = "chat"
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
        if (repo.writing()) {
            close.accepted = false
            root.toast(() => qsTr("Wait for the current Git operation to finish."))
        } else if (desk.anyRunning) {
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
    onCompactChanged: reviewOpen = !compact
    Component.onCompleted: previousWorkspace = current.workspace || 0
    property string inactivePath: ""
    onActiveChanged: {
        if (!active) {
            inactivePath = !hasWorkspace || modalOpen ? "" : current.path
            return
        }
        // Opening a new project already starts its own scan. A delayed second
        // scan can disable stage/commit buttons just as the user clicks them.
        if (inactivePath && current.path === inactivePath && !modalOpen && !repo.busy)
            repo.refresh()
        inactivePath = ""
    }
    Connections {
        target: root.desk
        function onSelected() {
            if (menu.visible)
                menu.close()
            if (root.previousWorkspace !== root.current.workspace || root.sessionDiff.path)
                root.closePreview()
            root.previousWorkspace = root.current.workspace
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
        title: qsTr("Add local project")
        options: FolderDialog.DontUseNativeDialog
        onAccepted: root.desk.openProject(selectedFolder)
    }
    // Opening the help dialog disables activation, but keeps its list of available keys.
    component CommandShortcut: Shortcut {
        required property string label
        property bool available: root.hasWorkspace
        enabled: available && !root.modalOpen
    }
    readonly property bool multipleTabs: hasWorkspace && desk.tabs.length > 1
    readonly property list<CommandShortcut> shortcuts: [
        CommandShortcut { sequence: "Ctrl+O"; label: qsTr("Add project"); available: true; onActivated: root.openFolder() },
        CommandShortcut { sequence: "Ctrl+,"; label: qsTr("Settings"); available: true; onActivated: root.settings() },
        CommandShortcut { sequence: "Ctrl+/"; label: qsTr("Keyboard shortcuts"); available: true; onActivated: root.dialog("shortcuts") },
        CommandShortcut { sequence: "Ctrl+N"; label: qsTr("New workspace"); onActivated: root.dialog("workspace") },
        CommandShortcut { sequence: "Ctrl+K"; label: qsTr("History"); onActivated: root.dialog("history") },
        CommandShortcut { sequence: "Ctrl+T"; label: qsTr("New tab with the same agent"); onActivated: root.desk.addTab(root.current.agent) },
        CommandShortcut { sequence: "Ctrl+Tab"; label: qsTr("Next tab"); available: root.multipleTabs; onActivated: root.switchTab(1) },
        CommandShortcut { sequence: "Ctrl+Shift+Tab"; label: qsTr("Previous tab"); available: root.multipleTabs; onActivated: root.switchTab(-1) },
        CommandShortcut {
            id: closeShortcut
            sequence: "Ctrl+W"
            readonly property var action: {
                if (!root.hasWorkspace)
                    return null
                if (root.page === "preview")
                    return {label: qsTr("Close preview"), run: root.closePreview}
                if (root.page === "command")
                    return {label: qsTr("Close command panel"), run: () => { root.page = "chat" }}
                if (root.multipleTabs && !root.current.busy)
                    return {label: qsTr("Close tab"), run: () => root.desk.closeTab(root.current.id)}
                return null
            }
            label: action ? action.label : ""
            available: !!action
            onActivated: closeShortcut.action.run()
        },
        CommandShortcut { sequence: "Ctrl+B"; label: qsTr("Toggle sidebar"); onActivated: root.toggleSide() },
        CommandShortcut { sequence: "Ctrl+Shift+D"; label: qsTr("Toggle file panel"); onActivated: root.toggleReview() },
        CommandShortcut { sequence: "Ctrl+L"; label: qsTr("Focus message box"); onActivated: root.focusEditor() },
        CommandShortcut {
            sequence: "Ctrl+`"
            label: qsTr("Open command panel")
            available: root.canOpenCommand
            onActivated: root.page = "command"
        },
        CommandShortcut { sequence: "F5"; label: qsTr("Refresh files and changes"); onActivated: root.repo.refresh() },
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
                anchors.rightMargin: root.reviewOpen && !root.compact ? review.width : 0
                spacing: 0
                WorkspaceHeader { shell: root; Layout.fillWidth: true }
                StackLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    currentIndex: root.page === "chat" ? 0 : root.page === "preview" ? 1 : 2
                    Chat { shell: root }
                    Inspector { shell: root }
                    CommandPane { shell: root }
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
            ReviewPane {
                id: review
                objectName: "reviewPane"
                shell: root
                visible: root.reviewOpen
                anchors.right: parent.right
                width: root.compact ? Math.max(325, root.reviewWidth) : Math.min(root.reviewWidth, root.width * 0.29)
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
                x: review.x - 3
                width: 6
                z: 4
                height: parent.height
                visible: review.visible && !root.compact
                cursorShape: Qt.SplitHCursor
                onPositionChanged: mouse => { if (pressed) root.reviewWidth = Math.max(264, Math.min(530, root.width - x - mouse.x)) }
                onDoubleClicked: root.reviewWidth = 322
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
