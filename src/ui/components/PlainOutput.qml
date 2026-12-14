import QtQuick
import QtQuick.Controls.Basic
import "../themes"

ScrollView {
    id: view
    property alias text: content.text
    property alias contentHeightHint: content.implicitHeight
    property alias size: content.font.pixelSize
    property alias insetTop: content.topPadding
    property alias insetBottom: content.bottomPadding
    property bool autoscroll: false
    property int reveal: 0
    function position() {
        if (autoscroll)
            content.cursorPosition = content.length
        else
            content.cursorPosition = Math.max(0, Math.min(reveal, content.length))
    }
    onRevealChanged: Qt.callLater(position)
    property bool mono: true
    clip: true
    contentWidth: availableWidth
    ScrollBar.horizontal.policy: ScrollBar.AlwaysOff
    ScrollBar.vertical.width: 8

    TextArea {
        id: content
        font.family: view.mono ? T.mono : T.sans
        font.pixelSize: 13
        font.hintingPreference: Font.PreferNoHinting
        color: T.body
        padding: 12
        rightPadding: 16
        wrapMode: TextEdit.Wrap
        textFormat: TextEdit.PlainText
        readOnly: true
        selectByMouse: true
        selectionColor: T.selection
        selectedTextColor: T.ink
        background: null
        onTextChanged: Qt.callLater(view.position)
    }
}
