import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Relay.Text

Pane {
    id: composer

    required property string statusText
    required property real editorHeightLimit
    required property var connection
    readonly property bool tooLong: editor.length > connection.maxMessageLength
    readonly property bool ready: connection.canSend && !tooLong && !editor.inputMethodComposing && editor.text.trim().length > 0
    property int submittedPosition: 0

    function focusEditor(): void {
        editor.forceActiveFocus();
    }

    function send(): void {
        if (!ready)
            return;
        submittedPosition = editor.cursorPosition;
        if (connection.sendMessage(DraftText.read(editor.textDocument)))
            focusEditor();
    }

    Connections {
        target: composer.connection
        function onMessageAccepted() {
            // clear() is undoable. A sent prompt must leave the undo history too.
            editor.text = "";
        }
    }

    padding: 14
    leftPadding: 20
    topPadding: 18
    background: Rectangle {
        radius: 20
        color: composer.palette.base
        border.color: editor.activeFocus ? Qt.alpha(composer.palette.highlight, 0.6) : composer.palette.mid
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 10

        ScrollView {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(Math.max(58, editor.implicitHeight), composer.editorHeightLimit)
            contentWidth: availableWidth
            ScrollBar.horizontal.policy: ScrollBar.AlwaysOff
            clip: true
            focus: true

            TextArea {
                id: editor
                objectName: "draft"
                focus: true
                readOnly: composer.connection.sending
                // TextArea moves the cursor to the end when readOnly changes.
                onReadOnlyChanged: cursorPosition = Math.min(composer.submittedPosition, length)
                padding: 0
                leftPadding: 0
                rightPadding: 12
                background: null
                textFormat: TextEdit.PlainText
                wrapMode: TextEdit.Wrap
                placeholderText: qsTr("Message Codex…")
                Accessible.name: qsTr("Message")
                color: composer.palette.windowText
                font.pixelSize: 16
                Keys.onPressed: event => {
                    if (event.key !== Qt.Key_Return && event.key !== Qt.Key_Enter)
                        return;
                    if (editor.inputMethodComposing || event.isAutoRepeat) {
                        event.accepted = true;
                        return;
                    }
                    if ((event.modifiers & ~Qt.KeypadModifier) === Qt.NoModifier && composer.connection.canSend) {
                        event.accepted = true;
                        composer.send();
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 8

            Label {
                id: status
                objectName: "draftStatus"
                Layout.fillWidth: true
                text: composer.tooLong ? qsTr("Message too long · %1 characters max").arg(composer.connection.maxMessageLength) : composer.statusText
                textFormat: Text.PlainText
                color: composer.palette.placeholderText
                font.pixelSize: 13
                maximumLineCount: 1
                elide: Text.ElideRight
            }

            RoundButton {
                id: sendButton
                objectName: "send"
                enabled: composer.ready
                onClicked: composer.send()
                text: qsTr("Send")
                Accessible.description: status.text
                ToolTip.visible: hovered
                ToolTip.text: qsTr("Enter to send · Shift+Enter for a new line")
                display: AbstractButton.IconOnly
                icon.source: "icons/send.svg"
                icon.color: enabled ? composer.palette.highlightedText : composer.palette.brightText
                icon.width: 20
                icon.height: 20
                implicitWidth: 36
                implicitHeight: 36
                background: Rectangle {
                    radius: width / 2
                    color: sendButton.enabled ? composer.palette.highlight : composer.palette.button
                    opacity: sendButton.hovered || sendButton.down ? 0.85 : 1
                    border.color: sendButton.visualFocus ? composer.palette.windowText : "transparent"
                }
            }
        }
    }
}
