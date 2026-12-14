import QtQuick
import "../themes"

Rectangle {
    id: icon
    required property string project
    property bool busy: false
    property bool waiting: false
    readonly property bool atlas: project === "atlas-web"
    readonly property bool orbit: project === "orbit-api"
    readonly property bool kit: project === "ui-kit"
    implicitWidth: 18
    implicitHeight: 18
    color: atlas ? "#18181b" : orbit ? "#b56461" : kit ? "#fdfdfd" : "#535365"
    border.color: kit ? "#d1d1d5" : "transparent"
    radius: 5
    Glyph {
        anchors.centerIn: parent
        size: 13
        color: icon.kit ? T.ink : "white"
        visible: icon.kit || icon.atlas
        name: icon.atlas ? "waypoints" : "panels-top-left"
    }
    LabelText {
        anchors.centerIn: parent
        visible: !icon.kit && !icon.atlas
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
