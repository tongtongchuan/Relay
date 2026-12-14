pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import "../components"
import "../themes"

ColumnLayout {
    id: form
    required property var dialog
    function focusInitial() { input.forceActiveFocus() }
    readonly property var repo: dialog.shell.repo
    readonly property bool commit: dialog.page === "commit"
    property var reviewedRevision
    Component.onCompleted: reviewedRevision = repo.commitRevision
    readonly property bool stale: commit && reviewedRevision !== repo.commitRevision
    readonly property var staged: repo.changes.filter(f => f.staged)
    readonly property bool existing: repo.branches.includes(input.text.trim())
    property bool submitted: false
    spacing: 12
    function apply() {
        if (!submit.enabled)
            return
        submitted = true
        if (commit)
            repo.commit(input.text, reviewedRevision)
        else
            repo.createWorktree(input.text.trim())
    }
    Connections {
        target: form.repo
        function onCommitted() { if (form.commit && form.submitted) form.dialog.close() }
        function onBusyChanged() { if (!form.repo.busy) form.submitted = false }
    }
    Connections {
        target: form.dialog.desk
        function onWorktreeFinished(session) {
            if (!form.commit && form.submitted && form.dialog.visible && form.dialog.sameSession) {
                const desk = form.dialog.desk
                form.dialog.close()
                if (session)
                    desk.select(session)
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        Glyph { name: "git-branch"; size: 15 }
        LabelText { text: form.repo.branch; Layout.fillWidth: true; elide: Text.ElideMiddle; size: 13 }
        LabelText {
            size: 13
            visible: form.commit
            color: T.muted
            text: qsTr("已暂存 %1 个文件").arg(form.staged.length)
        }
    }
    ListView {
        id: list
        visible: form.commit && !!count
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(count * 29, 155)
        model: form.staged
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        ScrollBar.vertical: ScrollBar { width: 7 }
        delegate: RowLayout {
            id: stagedFile
            required property var modelData
            height: 29
            width: list.width - 10
            FileBadge { filename: stagedFile.modelData.name }
            LabelText { Layout.fillWidth: true; text: stagedFile.modelData.path; size: 13; elide: Text.ElideMiddle }
            LabelText {
                objectName: "commitStatus_" + stagedFile.modelData.path
                text: stagedFile.modelData.status
                color: T.muted
                size: 12
            }
        }
    }
    LabelText {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: T.muted
        size: 13
        text: form.commit ? form.staged.length
            ? qsTr("仅提交暂存区内容，使用本机 GPG 密钥签名。请确认暂存文件与签名配置。")
            : qsTr("暂无已暂存的文件。点击变更列表中文件右侧的图标进行暂存。")
            : qsTr("选择未被占用的本地分支，或输入新分支名。Relay 会在仓库旁创建独立工作树并打开新工作区。")
    }
    RowLayout {
        Layout.fillWidth: true
        Field {
            id: input
            objectName: form.commit ? "commitMessage" : "branchName"
            placeholderText: form.commit ? qsTr("提交说明") : qsTr("分支名")
            Layout.fillWidth: true
            enabled: !form.submitted
            onAccepted: form.apply()
        }
        ActionButton {
            visible: !form.commit
            glyph: "git-branch"
            tip: qsTr("选择本地分支")
            arrow: true
            enabled: form.repo.branches.length > 0
            onClicked: form.dialog.shell.choices(this, form.repo.branches.map(name => ({
                key: name, label: name, icon: "git-branch", disabled: name === form.repo.branch,
                checked: input.text === name
            })), name => input.text = name, 260)
        }
    }
    LabelText {
        visible: form.submitted || form.stale || !!form.repo.error
        Layout.fillWidth: true
        text: form.submitted ? qsTr("正在处理，请稍候…")
            : form.stale ? qsTr("暂存内容或提交目标已更改。请关闭窗口并重新确认。") : form.repo.error
        color: form.submitted ? T.muted : T.red
        wrapMode: Text.Wrap
        maximumLineCount: 4
        elide: Text.ElideRight
        size: 12
    }
    RowLayout {
        Layout.fillWidth: true
        Item { Layout.fillWidth: true }
        ActionButton { text: qsTr("关闭"); onClicked: form.dialog.close() }
        ActionButton {
            id: submit
            objectName: "performGit"
            variant: "primary"
            implicitHeight: 34
            text: form.commit ? qsTr("签名并提交") : form.existing ? qsTr("检出到工作树") : qsTr("创建分支和工作树")
            enabled: !form.repo.busy && !form.stale && !!input.text.trim()
                     && (form.commit ? !!form.staged.length : form.repo.branch !== input.text.trim())
            onClicked: form.apply()
        }
    }
}
