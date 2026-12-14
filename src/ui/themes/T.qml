pragma Singleton
import QtQuick

QtObject {
    readonly property color ink: "#18181b"
    readonly property color body: "#303034"
    readonly property color muted: "#707078"
    readonly property color soft: "#94949c"
    readonly property color line: "#e3e3e7"
    readonly property color surface: "#f4f4f5"
    readonly property color inset: "#fafafa"
    readonly property color hover: "#eaeaec"
    readonly property color pressed: "#dfdfe2"
    readonly property color selection: "#d6e7fd"
    readonly property color focus: "#a1a1aa"
    readonly property color green: "#267445"
    readonly property color red: "#c43a30"
    readonly property color blue: "#1683e7"
    readonly property color purple: "#7251bc"
    readonly property color amber: "#986524"
    readonly property string sans: "Inter"
    readonly property string mono: "JetBrains Mono"
    readonly property bool mac: Qt.platform.os === "osx"
    readonly property string ctrl: mac ? "⌘" : "Ctrl"
    readonly property int header: 44
    readonly property int tabs: 35

    function agentIcon(name) {
        return name === "Codex" ? "orbit" : name === "Pi" ? "pi" : "plug"
    }
    function compactNumber(value) {
        return value >= 1000 ? (value / 1000).toFixed(1).replace(/\.0$/, "") + "k" : String(value)
    }
    function basename(path) {
        return (path || "").split("/").pop()
    }
}
