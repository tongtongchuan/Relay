pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

Item {
    id: chat
    required property var shell
    readonly property var desk: shell.desk
    readonly property var current: shell.current
    readonly property int gutter: Math.max(width > 620 ? 28 : 20, Math.floor((width - 940) / 2))
    readonly property bool compact: shell.height < 720
    function focusEditor() { composer.focusEditor() }
    function insertReference(path) { composer.insertReference(path) }
    function suggestTest() { composer.suggestTest() }
    function queueEnd() {
        if (thread.follow && visible)
            Qt.callLater(thread.end)
    }
    onVisibleChanged: if (visible) queueEnd()
    Connections {
        target: chat.desk.messages
        function onTailChanged() { chat.queueEnd() }
        function onLatestLoaded() { thread.followLatest() }
    }
    Connections {
        target: chat.desk
        function onSelected() {
            thread.follow = chat.desk.messages.matchRow < 0
            if (thread.follow)
                chat.queueEnd()
            else
                Qt.callLater(thread.focusMatch)
        }
    }
    ColumnLayout {
        anchors.fill: parent
        spacing: 0
        Item {
            Layout.fillHeight: true
            Layout.fillWidth: true
            ListView {
                id: thread
                objectName: "conversation"
                property bool follow: true
                function focusMatch() {
                    const row = chat.desk.messages.matchRow
                    if (row >= 0) {
                        forceLayout()
                        positionViewAtIndex(row, ListView.Center)
                    }
                }
                function followLatest() {
                    follow = true
                    chat.queueEnd()
                }
                function end() {
                    if (follow) {
                        forceLayout()
                        positionViewAtEnd()
                    }
                }
                anchors.fill: parent
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                model: chat.desk.messages
                cacheBuffer: 700
                ScrollBar.vertical: ScrollBar {
                    width: 8
                    onPressedChanged: thread.follow = !pressed && thread.atYEnd
                }
                onContentHeightChanged: chat.queueEnd()
                onHeightChanged: chat.queueEnd()
                onMovementStarted: follow = false
                onMovementEnded: follow = atYEnd && !chat.desk.messages.hasLater
                header: Item {
                    width: thread.width
                    height: chat.desk.messages.hasEarlier ? 53 : 13
                    ActionButton {
                        anchors.centerIn: parent
                        visible: chat.desk.messages.hasEarlier
                        text: qsTr("加载更早的消息")
                        iconSize: 14
                        glyph: "history"
                        onClicked: {
                            thread.follow = false
                            const prior = chat.desk.messages.earlier()
                            thread.positionViewAtIndex(prior, ListView.Beginning)
                        }
                    }
                }
                delegate: MessageItem {
                    shell: chat.shell
                    width: thread.width
                    margin: chat.gutter
                }
                footer: Item {
                    width: thread.width
                    height: chat.desk.messages.hasLater ? 60 : chat.current.busy && !chat.current.waiting ? 42 : 13
                    ActionButton {
                        visible: chat.desk.messages.hasLater
                        anchors.centerIn: parent
                        text: qsTr("加载后续消息")
                        glyph: "chevron-down"
                        onClicked: chat.desk.messages.later()
                    }
                    Row {
                        x: chat.gutter; y: 7; spacing: 9
                        visible: chat.current.busy && !chat.current.waiting && !chat.desk.messages.hasLater
                        Glyph {
                            name: "loader-circle"
                            size: 15
                            color: T.muted
                            anchors.verticalCenter: parent.verticalCenter
                            RotationAnimation on rotation { running: chat.current.busy; loops: Animation.Infinite; from: 0; to: 360; duration: 1500 }
                        }
                        LabelText {
                            size: 13
                            color: T.muted
                            text: chat.current.saving ? qsTr("等待保存会话…") : chat.current.stopping
                                ? qsTr("正在停止…") : qsTr("%1 正在工作…").arg(chat.current.agent)
                        }
                    }
                }
            }
            Column {
                anchors.centerIn: parent
                visible: thread.count === 0 && !chat.current.busy
                width: Math.min(parent.width - 70, 470)
                spacing: 12
                Glyph { name: T.agentIcon(chat.current.agent); size: 28; anchors.horizontalCenter: parent.horizontalCenter }
                LabelText {
                    text: qsTr("与 %1 开始对话").arg(chat.current.agent)
                    size: 19
                    strong: true
                    anchors.horizontalCenter: parent.horizontalCenter
                }
                LabelText {
                    width: parent.width
                    text: chat.shell.demo ? qsTr("发送「运行测试」体验审批，或添加本地项目开始工作。")
                                          : chat.current.path
                    color: T.muted
                    size: 13
                    horizontalAlignment: Text.AlignHCenter
                    elide: Text.ElideMiddle
                }
                ActionButton {
                    visible: chat.shell.demo
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: qsTr("添加项目")
                    glyph: "folder-plus"
                    variant: "outline"
                    onClicked: chat.shell.openFolder()
                }
            }
            ActionButton {
                objectName: "jumpLatest"
                visible: chat.desk.messages.hasLater || !thread.follow && !thread.atYEnd
                anchors.right: parent.right
                anchors.rightMargin: chat.gutter
                anchors.bottom: parent.bottom
                anchors.bottomMargin: 10
                variant: "outline"
                glyph: "arrow-down"
                radius: 16
                tip: qsTr("回到最新消息")
                onClicked: {
                    if (chat.desk.messages.hasLater)
                        chat.desk.messages.latest()
                    else
                        thread.followLatest()
                }
            }
        }
        ApprovalCard {
            id: approval
            objectName: "approvalCard"
            desk: chat.desk
            visible: chat.current.waiting
            maximum: Math.min(280, Math.round(chat.height * 0.45))
            Layout.fillWidth: true
            Layout.leftMargin: chat.gutter
            Layout.rightMargin: chat.gutter
            Layout.bottomMargin: 10
        }
        ActionButton {
            visible: chat.desk.tabs.length > 1 && !chat.current.waiting && !chat.compact
            objectName: "agentList"
            Layout.leftMargin: chat.gutter
            Layout.bottomMargin: 11
            text: qsTr("%1 个智能体").arg(chat.desk.tabs.length)
            glyph: "circle-dot"
            iconColor: T.blue
            iconSize: 13
            tone: T.muted
            size: 12
            implicitHeight: 28
            variant: "outline"
            fill: "white"
            radius: 14
            onClicked: {
                const items = chat.desk.tabs.map((tab, index) => ({
                    key: tab.id, icon: T.agentIcon(tab.agent), label: tab.agent + " · " + (index + 1),
                    hint: tab.waiting ? qsTr("等待审批") : tab.busy ? qsTr("运行中") : tab.updated,
                    checked: tab.id === chat.current.id
                }))
                chat.shell.choices(this, items, id => chat.desk.select(id))
            }
        }
        Composer {
            id: composer
            shell: chat.shell
            Layout.fillWidth: true
            Layout.leftMargin: chat.gutter
            Layout.rightMargin: chat.gutter
            Layout.bottomMargin: chat.compact ? 10 : 17
            onSubmitted: { thread.follow = true; chat.queueEnd() }
        }
    }
}
