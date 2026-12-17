import QtQuick

Palette {
    required property bool darkMode

    window: darkMode ? "#1b1c20" : "#ffffff"
    windowText: darkMode ? "#f3f4f7" : "#1e2027"
    alternateBase: darkMode ? "#151619" : "#f6f7f9"
    base: darkMode ? "#24252b" : "#ffffff"
    mid: darkMode ? "#3a3b44" : "#e5e7ec"
    placeholderText: darkMode ? "#a4a8b6" : "#707584"
    highlight: darkMode ? "#99a8ff" : "#5264da"
    highlightedText: darkMode ? "#151619" : "#ffffff"
    button: darkMode ? "#464957" : "#d5d9e2"
    brightText: "#ffffff"

    readonly property color online: darkMode ? "#55cc9c" : "#23ae7a"
    readonly property color connecting: darkMode ? "#edb761" : "#dda040"
    readonly property color offline: darkMode ? "#ef8480" : "#dc635f"
}
