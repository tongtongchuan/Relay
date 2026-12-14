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
    readonly property bool demo: !!current.demo
    readonly property var changes: demo || !repo.isGit ? desk.changes : repo.changes
    readonly property bool hasGit: !demo && repo.isGit
    property string page: "chat"
    property string previewPath: ""
    property string previewMode: ""
    property var sample: ({})
    readonly property var preview: sample.path ? sample : repo.preview
    property int previousWorkspace: current.workspace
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
    title: current.title + " — Relay"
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
        sample = ({})
        if (demo || mode === "agent" || (!hasGit && mode !== "file")) {
            sample = desk.sessionPreview(path)
            if (!sample.path)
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
        sample = ({})
        if (page === "preview")
            page = "chat"
        repo.inspect("", "")
    }
    function runSample() { chat.suggestTest() }
    function switchTab(direction) {
        const tabs = desk.tabs
        const pos = tabs.findIndex(row => row.id === current.id)
        if (tabs.length > 1)
            desk.select(tabs[(pos + direction + tabs.length) % tabs.length].id)
        page = "chat"
    }
    function focusEditor() {
        closeOverlays()
        page = "chat"
        Qt.callLater(chat.focusEditor)
    }
    function attach(path) {
        focusEditor()
        chat.insertReference(path)
    }
    function selectAgent(anchor) {
        const items = ["Codex", "Pi", "ACP"].map(name => ({
            key: name, icon: T.agentIcon(name), label: name,
            hint: demo ? qsTr("离线演示") : desk.profiles.get(name).available ? qsTr("已找到本地程序") : qsTr("需在设置中配置")
        }))
        if (!demo)
            items.push({divider: true}, {key: "command", icon: "square-terminal", label: qsTr("运行命令")})
        choices(anchor, items, key => {
            if (key === "command")
                page = "command"
            else
                desk.addTab(key)
        })
    }
    function toast(text) {
        toastLabel.text = text
        toastTimer.restart()
    }
    function dismissOrStop() {
        if (overlayOpen)
            closeOverlays()
        else if (page !== "chat")
            page = "chat"
        else if (current.busy)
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
            root.toast(qsTr("请等待当前 Git 操作完成。"))
        } else if (desk.anyRunning) {
            close.accepted = false
            if (quitting)
                root.toast(qsTr("正在停止任务并保存会话，完成后将自动退出。"))
            else if (dialogs.page !== "quit")
                dialog("quit")
        } else if (!desk.prepareClose()) {
            close.accepted = false
            quitting = false
        }
    }
    onNarrowChanged: sideOpen = !narrow
    onCompactChanged: reviewOpen = !compact
    Component.onCompleted: previousWorkspace = current.workspace
    property string inactivePath: ""
    onActiveChanged: {
        if (!active) {
            inactivePath = demo || modalOpen ? "" : current.path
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
            if (root.previousWorkspace !== root.current.workspace || root.sample.path)
                root.closePreview()
            root.previousWorkspace = root.current.workspace
            root.page = "chat"
            root.closeOverlays()
            Qt.callLater(chat.focusEditor)
        }
        function onChangesChanged() {
            if (root.sample.path && !root.desk.parsing) {
                root.sample = root.desk.sessionPreview(root.previewPath)
                if (!root.sample.path)
                    root.closePreview()
            }
        }
        function onNotice(text) { root.toast(text) }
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
        title: qsTr("添加本地项目")
        options: FolderDialog.DontUseNativeDialog
        onAccepted: root.desk.openProject(selectedFolder)
    }
    Shortcut { enabled: !root.modalOpen && !root.demo; sequence: "F5"; onActivated: root.repo.refresh() }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+K"; onActivated: root.dialog("history") }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+N"; onActivated: root.dialog("workspace") }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+T"; onActivated: root.desk.addTab(root.current.agent) }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+O"; onActivated: root.openFolder() }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+B"; onActivated: root.toggleSide() }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+Shift+D"; onActivated: root.toggleReview() }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+L"; onActivated: root.focusEditor() }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+,"; onActivated: root.settings() }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+/"; onActivated: root.dialog("shortcuts") }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+Tab"; onActivated: root.switchTab(1) }
    Shortcut { enabled: !root.modalOpen; sequence: "Ctrl+Shift+Tab"; onActivated: root.switchTab(-1) }
    Shortcut { enabled: !root.modalOpen && !root.demo; sequence: "Ctrl+`"; onActivated: root.page = "command" }
    Shortcut { enabled: !root.modalOpen; sequence: "Escape"; onActivated: root.dismissOrStop() }
    Shortcut {
        enabled: !root.modalOpen
        sequence: "Ctrl+W"
        onActivated: {
            if (root.page === "preview")
                root.closePreview()
            else if (root.page === "command")
                root.page = "chat"
            else
                root.desk.closeTab(root.current.id)
        }
    }

    ColumnLayout {
        id: center
        anchors.fill: parent
        anchors.leftMargin: root.sideOpen && !root.narrow ? side.width : 0
        anchors.rightMargin: root.reviewOpen && !root.compact ? review.width : 0
        spacing: 0
        WorkspaceHeader { shell: root; Layout.fillWidth: true }
        StackLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            currentIndex: root.page === "chat" ? 0 : root.page === "preview" ? 1 : 2
            Chat { id: chat; shell: root }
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
