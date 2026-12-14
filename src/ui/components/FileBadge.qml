import QtQuick
import "../themes"

Item {
    id: badge
    required property string filename
    readonly property string suffix: filename.split(".").pop().toLowerCase()
    readonly property bool react: ["tsx", "jsx"].includes(suffix)
    readonly property bool script: ["ts", "js", "py", "go", "rs", "qt", "qml", "css", "cpp", "c", "h"].includes(suffix)
    implicitWidth: 16
    implicitHeight: 16
    Rectangle {
        anchors.centerIn: parent
        visible: badge.script
        width: 14
        height: 14
        radius: 2
        color: badge.suffix === "js" ? "#d6ae4c" : badge.suffix === "qml" ? "#47ab71"
             : badge.suffix === "ts" ? "#43bce7" : "#5588b8"
        LabelText {
            anchors.centerIn: parent
            text: badge.suffix === "cpp" ? "C+" : badge.suffix.slice(0, 2).toUpperCase()
            size: 8
            strong: true
            color: "white"
        }
    }
    Glyph {
        anchors.centerIn: parent
        visible: !badge.script
        size: 14
        name: badge.react ? "atom" : badge.suffix === "json" ? "braces" : badge.suffix === "md" ? "book-open"
             : ["png", "svg", "jpg", "webp"].includes(badge.suffix) ? "image" : "file-text"
        color: badge.react ? "#31b6e2" : badge.suffix === "json" ? T.amber : badge.suffix === "md" ? "#6382b0" : T.muted
    }
}
