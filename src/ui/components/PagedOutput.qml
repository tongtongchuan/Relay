pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../themes"

// Keep one bounded text layout alive. Copying uses the original, unabridged string.
Rectangle {
    id: panel
    required property string source
    required property int pageSize
    required property string stamp
    property int matchOffset: 0
    property int maximum: 240
    property bool follow: false
    property bool mono: true
    property int selected: -1
    readonly property int count: Math.max(1, Math.ceil(source.length / pageSize))
    readonly property int page: Math.max(0, Math.min(count - 1, selected >= 0 ? selected
                              : follow ? count - 1 : pageAt(matchOffset)))
    readonly property string pageText: count === 1 ? source : source.slice(boundary(page), boundary(page + 1))
    signal copyRequested()
    onFollowChanged: {
        if (!follow && selected < 0)
            selected = count - 1
    }
    implicitHeight: Math.min(maximum, Math.max(62, output.contentHeightHint + 32))
    radius: 9
    color: T.inset

    function pageAt(offset) {
        // A surrogate pair can pull the start of the next page back one unit.
        const index = Math.floor(Math.max(0, offset) / pageSize)
        return offset >= boundary(index + 1) ? index + 1 : index
    }
    function boundary(index) {
        const pos = Math.min(source.length, index * pageSize)
        const ch = source.charCodeAt(pos)
        return pos > 0 && ch >= 0xdc00 && ch <= 0xdfff ? pos - 1 : pos
    }
    RowLayout {
        height: 30
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: 12
        anchors.rightMargin: 4
        spacing: 5
        LabelText {
            text: panel.count > 1 ? qsTr("Plain text  ·  %1").arg(panel.stamp) : panel.stamp
            size: 11
            color: T.muted
            elide: Text.ElideRight
            Layout.fillWidth: true
        }
        ActionButton {
            objectName: panel.objectName + "Previous"
            visible: panel.count > 1
            enabled: panel.page > 0
            glyph: "chevron-left"
            implicitHeight: 24
            tip: qsTr("Previous page")
            onClicked: panel.selected = panel.page - 1
        }
        LabelText {
            visible: panel.count > 1
            text: qsTr("%1 / %2").arg(panel.page + 1).arg(panel.count)
            size: 11
            color: T.muted
        }
        ActionButton {
            objectName: panel.objectName + "Next"
            visible: panel.count > 1
            enabled: panel.page + 1 < panel.count
            glyph: "chevron-right"
            implicitHeight: 24
            tip: qsTr("Next page")
            onClicked: panel.selected = panel.follow && panel.page + 2 === panel.count ? -1 : panel.page + 1
        }
        ActionButton {
            objectName: panel.objectName + "Copy"
            glyph: "copy"
            iconSize: 13
            implicitHeight: 24
            tip: qsTr("Copy full text")
            onClicked: panel.copyRequested()
        }
    }
    PlainOutput {
        id: output
        anchors.fill: parent
        anchors.topMargin: 30
        insetTop: 2
        mono: panel.mono
        text: panel.pageText
        size: panel.mono ? 12 : 14
        autoscroll: panel.follow && panel.selected < 0
        reveal: panel.selected < 0 ? panel.matchOffset - panel.boundary(panel.page) : 0
    }
}
