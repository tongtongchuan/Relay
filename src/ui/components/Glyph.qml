import QtQuick
import "../themes/Icons.js" as Icons
import "../themes"

Text {
    property string name
    property int size: 17
    font.family: "lucide"
    font.pixelSize: size
    text: Icons.icons[name] || ""
    textFormat: Text.PlainText
    color: T.muted
    verticalAlignment: Text.AlignVCenter
    horizontalAlignment: Text.AlignHCenter
    Accessible.ignored: true
}
