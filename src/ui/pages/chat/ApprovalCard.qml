pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import "../../components"
import "../../themes"

Rectangle {
    id: approval
    required property var desk
    property int maximum: 230
    readonly property var request: desk.current.approval
    readonly property bool allowed: request.canAccept !== false && !desk.current.stopping
    implicitHeight: Math.min(maximum, 87 + output.contentHeightHint)
    radius: 12
    color: "#fffdf8"
    border.color: "#ebdabc"
    component DecisionButton: ActionButton {
        required property bool accept
        property var heldSession: null
        property var heldRevision
        onPressed: {
            heldSession = approval.desk.current.id
            heldRevision = approval.desk.current.approvalRevision
        }
        onCanceled: heldSession = null
        onClicked: {
            if (heldSession !== null)
                approval.desk.decide(accept, heldSession, heldRevision)
            heldSession = null
        }
    }
    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 11
        spacing: 6
        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 2
            spacing: 8
            Glyph { name: "shield-alert"; color: T.amber; size: 16 }
            LabelText {
                text: approval.request.title || qsTr("等待审批")
                size: 14
                strong: true
                Layout.fillWidth: true
                elide: Text.ElideRight
            }
            ActionButton {
                objectName: "copyApproval"
                glyph: "copy"
                implicitHeight: 23
                iconSize: 13
                tip: qsTr("复制审批内容")
                onClicked: approval.desk.copy(output.text)
            }
        }
        PlainOutput {
            id: output
            objectName: "approvalDetails"
            Layout.fillWidth: true
            Layout.fillHeight: true
            size: 12
            insetTop: 3
            insetBottom: 4
            text: [approval.request.reason, approval.request.detail].filter(Boolean).join("\n\n")
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 7
            LabelText {
                Layout.fillWidth: true
                elide: Text.ElideRight
                size: 12
                color: T.muted
                text: approval.desk.current.demo ? qsTr("演示不会执行真实命令") : approval.desk.current.agent
            }
            DecisionButton {
                objectName: "decline"
                accept: false
                text: qsTr("拒绝")
                variant: "outline"
                enabled: !approval.desk.current.stopping
            }
            DecisionButton {
                objectName: "approve"
                accept: true
                text: approval.request.scope || qsTr("允许一次")
                variant: "primary"
                enabled: approval.allowed
            }
        }
    }
}
