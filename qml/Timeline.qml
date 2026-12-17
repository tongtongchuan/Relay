pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic

ListView {
    id: view

    required property real messageWidth
    property bool following: true

    function followLatest(): void {
        following = true;
        Qt.callLater(scrollToEnd);
    }

    function scrollToEnd(): void {
        if (following && count && !atYEnd && !moving && !scrollbar.pressed)
            positionViewAtEnd();
    }

    function finishScrolling(): void {
        following = atYEnd;
        reading.remember();
    }

    // The current index tracks the same block through row moves and inserts,
    // even when a height change takes its delegate out of the reuse window.
    ItemSelectionModel {
        id: reading
        model: view.model
        property real offset: 0
        property real savedY: 0

        function remember(): void {
            if (view.following || view.moving || scrollbar.pressed)
                return;
            // Direct positioning can move the viewport without movementEnded.
            if (currentIndex.valid && savedY === view.contentY)
                return;
            const index = view.indexAt(1, view.contentY);
            if (index >= 0) {
                savedY = view.contentY;
                offset = view.contentY - view.itemAtIndex(index).y;
                setCurrentIndex(model.index(index, 0), ItemSelectionModel.NoUpdate);
            }
        }

        function restore(): void {
            if (view.following || view.moving || scrollbar.pressed || !currentIndex.valid)
                return;
            view.forceLayout();
            const index = currentIndex.row;
            if (!view.itemAtIndex(index))
                view.positionViewAtIndex(index, ListView.Beginning);
            const row = view.itemAtIndex(index);
            if (row) {
                const end = view.originY + view.contentHeight - view.height;
                view.contentY = Math.max(view.originY - view.topMargin,
                                         Math.min(row.y + Math.min(offset, row.height - 1), end));
                savedY = view.contentY;
            }
        }
    }

    Connections {
        target: view.model
        function onDataChanged() { reading.remember(); }
        function onRowsAboutToBeInserted() { reading.remember(); }
        function onRowsAboutToBeRemoved() { reading.remember(); }
        function onRowsAboutToBeMoved() { reading.remember(); }
        function onRowsMoved() { Qt.callLater(reading.restore); }
    }

    clip: true
    reuseItems: true
    // Keep the preceding block measured when a tall reply grows a short tail.
    // Otherwise height estimates can repeatedly trigger another jump to the end.
    displayMarginBeginning: height
    currentIndex: -1
    boundsBehavior: Flickable.StopAtBounds
    topMargin: 16
    header: view.model.historyTrimmed ? historyNotice : null
    Component {
        id: historyNotice
        Label {
            width: view.width
            bottomPadding: 16
            horizontalAlignment: Text.AlignHCenter
            color: view.palette.placeholderText
            text: qsTr("Earlier messages are no longer shown")
        }
    }
    footer: Item {
        height: 18
    }
    onMovementStarted: {
        reading.clearCurrentIndex();
        following = false;
    }
    onMovementEnded: finishScrolling()
    onMessageWidthChanged: reading.remember()
    onContentHeightChanged: Qt.callLater(following ? scrollToEnd : reading.restore)
    onHeightChanged: Qt.callLater(scrollToEnd)
    onCountChanged: {
        if (count === 0)
            following = true;
        Qt.callLater(scrollToEnd);
    }

    ScrollBar.vertical: ScrollBar {
        id: scrollbar
        onPressedChanged: {
            reading.clearCurrentIndex();
            if (pressed)
                view.following = false;
            else
                view.finishScrolling();
        }
    }

    delegate: Item {
        id: row

        required property bool fromUser
        required property string body
        required property bool continuation
        required property bool hasMore
        required property int index

        width: view.width
        height: message.y + message.height
        ListView.onPooled: text.deselect()
        // The view needs the new height before it positions a recycled row.
        ListView.onReused: message.forceLayout()

        Column {
            id: message
            x: (row.width - width) / 2
            y: row.index === 0 || row.continuation ? 0 : 24
            width: view.messageWidth
            spacing: 7

            Row {
                visible: !row.fromUser && !row.continuation
                spacing: 8

                Image {
                    width: 22
                    height: 22
                    source: "icons/relay.svg"
                    sourceSize: Qt.size(width * Screen.devicePixelRatio, height * Screen.devicePixelRatio)
                }

                Label {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Codex")
                    color: view.palette.windowText
                    font.pixelSize: 14
                    font.weight: Font.DemiBold
                }
            }

            Rectangle {
                readonly property int inset: row.fromUser ? 15 : 0
                readonly property real available: row.fromUser ? message.width * 0.87 : message.width

                x: message.width - width
                width: row.fromUser && !row.continuation && !row.hasMore ? Math.min(available, Math.ceil(text.contentWidth) + 2 * inset) : available
                height: text.implicitHeight + text.y + (row.fromUser && !row.hasMore ? 10 : 0)
                color: row.fromUser ? Qt.alpha(view.palette.highlight, 0.1) : "transparent"
                clip: row.fromUser
                radius: 16
                topLeftRadius: row.continuation ? 0 : radius
                topRightRadius: topLeftRadius
                bottomLeftRadius: row.hasMore ? 0 : radius
                bottomRightRadius: bottomLeftRadius

                TextEdit {
                    id: text
                    objectName: row.fromUser ? "userMessage" : "agentMessage"
                    x: parent.inset
                    y: row.fromUser && !row.continuation ? 10 : 0
                    // Wrapping must not depend on the bubble sized from contentWidth.
                    width: parent.available - 2 * x
                    // The next block already starts on a new visual line.
                    text: row.hasMore ? row.body.replace(/\r?\n$/, "") : row.body
                    textFormat: TextEdit.PlainText
                    horizontalAlignment: TextEdit.AlignLeft
                    // Avoid repeatedly searching a very long token for word breaks.
                    wrapMode: /\S{256}/.test(row.body) ? TextEdit.WrapAnywhere : TextEdit.Wrap
                    readOnly: true
                    selectByMouse: true
                    color: view.palette.windowText
                    font.pixelSize: 16
                    Accessible.name: row.fromUser ? qsTr("You") : qsTr("Codex")
                }
            }
        }
    }

    Button {
        objectName: "latest"
        visible: !view.following && !view.atYEnd && !view.moving
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        text: qsTr("Jump to latest")
        onClicked: view.followLatest()
        palette.buttonText: view.palette.windowText
        background: Rectangle {
            radius: height / 2
            color: view.palette.alternateBase
            border.color: view.palette.mid
        }
    }
}
