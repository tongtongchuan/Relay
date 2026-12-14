import QtQuick
import QtQuick.Controls.Basic
import "../themes"

AbstractButton {
    id: btn
    property string glyph: ""
    property string tip: ""
    property string variant: "ghost"
    property int iconSize: 15
    property int size: 13
    property bool primary: variant === "primary"
    property bool arrow: false
    property bool selected: false
    property bool alignLeft: false
    property int radius: 7
    property bool bold: false
    property color tone: primary ? "white" : text || selected || hovered ? T.ink : T.muted
    property color iconColor: tone
    property color fill: primary ? T.ink : selected ? T.surface
                                   : variant === "outline" ? T.inset : "transparent"
    implicitHeight: 30
    implicitWidth: Math.max(implicitHeight, parts.implicitWidth + (text ? 18 : 8))
    padding: 0
    activeFocusOnTab: true
    Accessible.name: text || tip
    hoverEnabled: true
    ToolTip.visible: hovered && !!tip && enabled
    ToolTip.text: tip
    ToolTip.delay: 600
    opacity: enabled ? 1 : 0.42
    background: Rectangle {
        radius: btn.radius
        color: btn.down ? (btn.primary ? "#38383e" : T.pressed)
             : btn.hovered ? (btn.primary ? "#303035" : T.hover) : btn.fill
        border.width: btn.visualFocus || btn.variant === "outline" ? 1 : 0
        border.color: btn.visualFocus ? T.focus : T.line
        Behavior on color { ColorAnimation { duration: 70 } }
    }
    contentItem: Item {
        Row {
            id: parts
            anchors.verticalCenter: parent.verticalCenter
            x: btn.alignLeft ? 10 : Math.round((parent.width - width) / 2)
            spacing: 7
            Glyph {
                name: btn.glyph
                visible: !!name
                size: btn.iconSize
                color: btn.iconColor
                anchors.verticalCenter: parent.verticalCenter
            }
            LabelText {
                visible: !!text
                text: btn.text
                size: btn.size
                strong: btn.bold
                color: btn.tone
                anchors.verticalCenter: parent.verticalCenter
            }
            Glyph {
                visible: btn.arrow
                name: "chevron-down"
                size: 12
                color: btn.primary ? "white" : T.muted
                anchors.verticalCenter: parent.verticalCenter
            }
        }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
}
