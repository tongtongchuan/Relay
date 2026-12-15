pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

ColumnLayout {
    id: page
    required property var dialog
    function focusInitial() { term.forceActiveFocus() }
    readonly property var desk: dialog.shell.desk
    property var results: []
    property bool waiting: false
    property bool enter: false
    spacing: 10
    function choose(index) {
        const selected = results[index]
        if (selected) {
            dialog.close()
            desk.select(selected.id, selected.matchId || 0, selected.matchOffset || 0)
        }
    }
    function refresh() {
        timer.stop()
        waiting = true
        desk.searchHistory(term.text)
    }
    Connections {
        target: page.desk
        function onHistoryReady(results) {
            if (timer.running)
                return
            page.results = results
            page.waiting = false
            list.currentIndex = 0
            list.positionViewAtBeginning()
            if (page.enter) {
                page.enter = false
                page.choose(list.currentIndex)
            }
        }
    }
    Timer { id: timer; interval: 160; onTriggered: page.refresh() }
    Component.onCompleted: refresh()
    Connections {
        target: page.dialog.shell.language
        function onChanged() { page.refresh() }
    }
    Field {
        id: term
        objectName: "search"
        Layout.fillWidth: true
        placeholderText: qsTr("Search sessions, folders, agents, or messages")
        onTextEdited: { page.waiting = true; page.enter = false; timer.restart() }
        onAccepted: {
            if (page.waiting) {
                page.enter = true
                if (timer.running)
                    page.refresh()
            } else
                page.choose(list.currentIndex)
        }
        Keys.onDownPressed: list.incrementCurrentIndex()
        Keys.onUpPressed: list.decrementCurrentIndex()
    }
    ListView {
        id: list
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(386, page.dialog.shell.height - 222)
        boundsBehavior: Flickable.StopAtBounds
        model: page.waiting ? [] : page.results
        clip: true
        ScrollBar.vertical: ScrollBar { width: 8 }
        LabelText { visible: !list.count; text: page.waiting ? qsTr("Searching…") : qsTr("No matching sessions"); anchors.centerIn: parent; color: T.muted }
        delegate: AbstractButton {
            id: row
            required property var modelData
            required property int index
            width: list.width - 6
            height: modelData.excerpt ? 72 : 53
            hoverEnabled: true
            padding: 9
            objectName: "history_" + index
            Accessible.name: modelData.title
            ToolTip.visible: hovered
            ToolTip.delay: 650
            ToolTip.text: modelData.path
            onClicked: page.choose(index)
            background: Rectangle {
                color: row.hovered || list.currentIndex === row.index ? T.surface : "transparent"
                radius: 8
            }
            contentItem: RowLayout {
                spacing: 9
                Glyph { name: T.agentIcon(row.modelData.agent); size: 16 }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 1
                    LabelText {
                        text: row.modelData.title
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        size: 14
                    }
                    LabelText {
                        visible: !!text
                        text: row.modelData.excerpt || ""
                        color: T.body
                        size: 12
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                    }
                    LabelText {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: [row.modelData.name, row.modelData.agent, row.modelData.archived ? qsTr("Archived") : ""].filter(Boolean).join("  ·  ")
                        size: 12
                        color: T.muted
                    }
                }
                LabelText { text: row.modelData.updated; size: 12; color: T.muted }
            }
        }
    }
    LabelText {
        color: T.muted
        size: 12
        text: qsTr("Select an archived session to restore it.")
        Layout.fillWidth: true
        wrapMode: Text.Wrap
    }
}
