pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import "../themes"

Popup {
    id: menu
    property var entries: []
    property var chosen: null
    property int menuWidth: 218
    parent: Overlay.overlay
    padding: 5
    width: Math.min(menuWidth, parent ? parent.width - 16 : menuWidth)
    height: Math.min(parent ? parent.height - 24 : 500, list.contentHeight + padding * 2, 450)
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    function show(anchor, items, action, preferredWidth) {
        if (visible)
            close()
        entries = items
        chosen = action
        menuWidth = preferredWidth || 218
        const pos = anchor.mapToItem(parent, 0, 0)
        x = Math.round(Math.max(8, Math.min(pos.x, parent.width - width - 8)))
        const ideal = items.reduce((sum, entry) => sum + (entry.divider ? 9 : entry.hint ? 51 : 32), 10)
        y = Math.round(pos.y + anchor.height + ideal + 12 > parent.height && pos.y > parent.height / 2
                        ? Math.max(8, pos.y - Math.min(450, ideal) - 5)
                        : Math.min(parent.height - Math.min(450, ideal) - 8, pos.y + anchor.height + 5))
        list.currentIndex = -1
        list.positionViewAtBeginning()
        open()
        list.forceActiveFocus()
    }
    function accept(entry) {
        if (!entry || entry.divider || entry.disabled)
            return
        const callback = chosen
        close()
        callback(entry.key)
    }
    background: Rectangle {
        radius: 10
        border.color: "#dcdce0"
        Rectangle {
            x: -2
            y: 2
            z: -1
            width: parent.width + 4
            height: parent.height + 2
            radius: 12
            color: "#0a000000"
        }
    }
    contentItem: ListView {
        id: list
        model: menu.entries
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ScrollBar { width: 7 }
        Keys.onReturnPressed: menu.accept(menu.entries[currentIndex])
        Keys.onEnterPressed: menu.accept(menu.entries[currentIndex])
        delegate: AbstractButton {
            id: item
            required property var modelData
            required property int index
            objectName: "option_" + (modelData.key || "")
            width: list.width
            height: modelData.divider ? 9 : modelData.hint ? 51 : 32
            enabled: !modelData.disabled && !modelData.divider
            Accessible.name: modelData.label || ""
            hoverEnabled: true
            activeFocusOnTab: false
            onClicked: menu.accept(modelData)
            background: Rectangle {
                radius: 6
                color: item.enabled && (item.hovered || item.index === list.currentIndex) ? T.surface : "transparent"
                Rectangle { visible: !!item.modelData.divider; width: parent.width - 12; height: 1; anchors.centerIn: parent; color: T.line }
            }
            contentItem: Item {
                opacity: item.enabled ? 1 : 0.45
                visible: !item.modelData.divider
                Glyph {
                    x: 8
                    anchors.verticalCenter: parent.verticalCenter
                    name: item.modelData.icon || ""
                    color: item.modelData.danger ? T.red : T.muted
                    size: 15
                }
                Column {
                    x: item.modelData.icon ? 33 : 9
                    width: parent.width - x - right.width - 14
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 2
                    LabelText {
                        width: parent.width
                        text: item.modelData.label || ""
                        size: 13
                        elide: Text.ElideRight
                        color: item.modelData.danger ? T.red : T.ink
                    }
                    LabelText {
                        visible: !!text
                        text: item.modelData.hint || ""
                        width: parent.width
                        size: 11
                        elide: Text.ElideMiddle
                        color: T.muted
                    }
                }
                Row {
                    id: right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.right: parent.right
                    anchors.rightMargin: 8
                    LabelText {
                        size: 11
                        text: item.modelData.keycap || ""
                        color: T.muted
                    }
                    Glyph { name: "check"; size: 15; visible: !!item.modelData.checked; color: T.ink }
                }
            }
            HoverHandler { cursorShape: Qt.PointingHandCursor }
        }
    }
}
