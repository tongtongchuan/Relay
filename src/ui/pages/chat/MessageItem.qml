pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../../components"
import "../../themes"

Item {
    id: card
    required property string kind
    required property string body
    required property string details
    required property string statusText
    required property bool matched
    required property int matchOffset
    readonly property int pageSize: 16384
    readonly property bool longText: prose && body.length > pageSize
    required property string stamp
    required property var shell
    required property int margin
    readonly property bool user: kind === "user"
    readonly property bool assistant: kind === "assistant"
    readonly property bool issue: kind === "error"
    readonly property bool prose: user || assistant || issue
    readonly property bool failed: statusText === "failed" || statusText === "declined" || statusText === "interrupted"
    readonly property bool running: statusText === "running" || statusText === "inProgress"
    readonly property int pad: user || issue ? 13 : 0
    property bool unfolded: !prose && matched
    height: prose ? (longText ? longMessage.height : bubble.height) + (user ? 25 : 26) : activity.height

    Rectangle {
        anchors.fill: parent
        visible: card.matched
        color: "#fff9e6"
    }
    HoverHandler { id: hovered }
    Item {
        id: content
        objectName: "messageContent"
        width: parent.width - 2 * card.margin
        height: parent.height
        anchors.horizontalCenter: parent.horizontalCenter
        Loader {
            id: longMessage
            y: card.user ? 3 : 14
            width: parent.width
            active: card.longText
            visible: active
            sourceComponent: PagedOutput {
                objectName: "messagePages"
                maximum: Math.min(450, card.shell.height * 0.47)
                pageSize: card.pageSize
                mono: false
                follow: card.running && !card.matched
                matchOffset: card.matchOffset
                source: card.body
                stamp: card.stamp
                onCopyRequested: card.shell.desk.copy(source)
            }
        }
        Rectangle {
            id: bubble
            visible: card.prose && !card.longText
            y: card.user ? 3 : 14
            x: card.user ? parent.width - width : 0
            width: card.user ? Math.min(parent.width * 0.85, measure.implicitWidth + 2 * card.pad + 1) : parent.width
            height: message.contentHeight + (card.pad ? 16 : 0)
            color: card.user ? T.surface : card.issue ? "#fff3f1" : "transparent"
            radius: 12
            LabelText { id: measure; visible: false; text: card.user && !card.longText ? card.body : ""; size: 15 }
            TextEdit {
                id: message
                objectName: card.user ? "userMessage" : "assistantMessage"
                anchors.centerIn: parent
                width: Math.max(1, parent.width - 2 * card.pad)
                readOnly: true
                selectByMouse: true
                selectionColor: T.selection
                selectedTextColor: T.ink
                wrapMode: TextEdit.Wrap
                textFormat: card.assistant && !card.running ? TextEdit.RichText : TextEdit.PlainText
                text: !card.prose || card.longText ? "" : textFormat === TextEdit.RichText ? card.shell.desk.markdown(card.body) : card.body
                font.family: T.sans
                font.pixelSize: 15
                font.hintingPreference: Font.PreferNoHinting
                color: card.issue ? T.red : T.ink
                activeFocusOnTab: false
                onLinkActivated: link => {
                    if (/^https?:\/\//i.test(link))
                        Qt.openUrlExternally(link)
                }
            }
        }
        ActionButton {
            visible: card.prose && !card.longText && hovered.hovered && !card.running
            x: bubble.x - width - 1
            y: bubble.y + (card.user ? 5 : 0)
            glyph: "copy"
            implicitWidth: Math.min(card.margin - 1, 22)
            implicitHeight: 23
            iconSize: 13
            tip: qsTr("Copy message") + " · " + card.stamp
            onClicked: card.shell.desk.copy(card.body)
        }
        Column {
            id: activity
            visible: !card.prose
            width: parent.width
            AbstractButton {
                id: tool
                objectName: "tool_" + card.kind
                width: parent.width
                height: 31
                padding: 0
                hoverEnabled: true
                Accessible.name: card.body
                Accessible.description: card.details
                background: Rectangle {
                    radius: 6
                    color: tool.hovered || tool.visualFocus ? T.inset : "transparent"
                }
                contentItem: RowLayout {
                    spacing: 9
                    Glyph {
                        name: ({"read":"file-text", "edit":"file-pen", "search":"search", "terminal":"square-terminal",
                                "approval":"shield-check", "tool":"plug", "plan":"list-checks"})[card.kind] || "info"
                        color: card.failed ? T.amber : card.running ? T.blue : T.muted
                        size: 15
                    }
                    LabelText {
                        text: ({"terminal": qsTr("Shell"), "edit": qsTr("Edit"), "read": qsTr("Read"),
                                "search": qsTr("Search"), "tool": qsTr("Tool")})[card.kind] || ""
                        visible: !!text && text !== card.body
                        size: 13
                        color: T.muted
                    }
                    LabelText {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: card.prose ? "" : card.body.slice(0, 512).split("\n", 1)[0]
                        size: 13
                        color: card.failed ? T.amber : T.muted
                    }
                    Glyph {
                        visible: card.running || card.failed
                        name: card.failed ? "circle-alert" : "loader-circle"
                        size: 14
                        color: card.failed ? T.red : T.blue
                        RotationAnimation on rotation { running: card.running; loops: Animation.Infinite; from: 0; to: 360; duration: 1500 }
                    }
                    Glyph {
                        visible: card.unfolded || tool.hovered || tool.visualFocus
                        name: card.unfolded ? "chevron-down" : "chevron-right"
                        size: 13
                    }
                }
                onClicked: card.unfolded = !card.unfolded
                HoverHandler { cursorShape: Qt.PointingHandCursor }
            }
            Loader {
                width: parent.width
                active: card.unfolded
                visible: active
                sourceComponent: PagedOutput {
                    objectName: "toolPages"
                    pageSize: card.pageSize
                    matchOffset: card.matchOffset
                    source: card.body + (card.details && card.details !== card.body ? "\n\n" + card.details : "")
                    stamp: card.stamp
                    follow: card.running && !card.matched
                    onCopyRequested: card.shell.desk.copy(source)
                }
            }
        }
    }
}
