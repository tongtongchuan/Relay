import QtQuick
import "../themes"

Rectangle {
    id: icon
    required property string project
    property bool busy: false
    property bool waiting: false
    implicitWidth: 18
    implicitHeight: 18
    color: "#535365"
    radius: 5
    LabelText {
        anchors.centerIn: parent
        text: icon.project.charAt(0).toUpperCase()
        strong: true
        color: "white"
        size: 11
    }
    Rectangle {
        visible: icon.busy || icon.waiting
        height: 8
        width: 8
        radius: 4
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: -2
        color: icon.waiting ? T.amber : T.blue
        border.color: "white"
    }
}
