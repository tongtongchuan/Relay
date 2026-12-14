import QtQuick
import "../themes"

Text {
    property int size: 14
    property bool strong: false
    font.family: T.sans
    font.pixelSize: size
    font.weight: strong ? Font.DemiBold : Font.Normal
    font.hintingPreference: Font.PreferNoHinting
    textFormat: Text.PlainText
    verticalAlignment: Text.AlignVCenter
    color: T.ink
}
