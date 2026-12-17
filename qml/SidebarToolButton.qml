import QtQuick
import QtQuick.Controls.Basic

ToolButton {
    id: control

    width: 34
    height: 34
    display: AbstractButton.IconOnly
    icon.color: hovered || visualFocus ? palette.windowText : palette.placeholderText
    icon.width: 20
    icon.height: 20
    opacity: enabled ? 1 : 0.45
    focusPolicy: Qt.TabFocus
    ToolTip.visible: hovered
    ToolTip.delay: 600

    background: Rectangle {
        radius: 7
        color: control.hovered || control.down ? control.palette.mid : "transparent"
        border.color: control.visualFocus ? control.palette.highlight : "transparent"
    }
}
