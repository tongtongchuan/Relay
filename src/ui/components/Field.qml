import QtQuick
import QtQuick.Controls.Basic
import "../themes"

TextField {
    id: input
    implicitHeight: 36
    leftPadding: 11
    rightPadding: 11
    font.family: T.sans
    font.pixelSize: 14
    font.hintingPreference: Font.PreferNoHinting
    color: T.ink
    placeholderTextColor: T.soft
    selectByMouse: true
    selectionColor: T.selection
    selectedTextColor: T.ink
    background: Rectangle {
        radius: 8
        border.color: input.activeFocus ? T.focus : T.line
        color: "white"
    }
}
