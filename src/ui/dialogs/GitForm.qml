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
            text: qsTr("Staged files · %1").arg(form.staged.length)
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
            ? qsTr("Only staged changes will be committed. Review the files and check your local GPG signing key.")
            : qsTr("No files are staged. Use the icon next to a file under Changes to stage it.")
            : qsTr("Choose a local branch that is not checked out, or enter a new branch name. Relay creates a worktree beside the repository and opens it in a new workspace.")
    }
    RowLayout {
        Layout.fillWidth: true
        Field {
            id: input
            objectName: form.commit ? "commitMessage" : "branchName"
            placeholderText: form.commit ? qsTr("Commit message") : qsTr("Branch name")
            Layout.fillWidth: true
            enabled: !form.submitted
            onAccepted: form.apply()
        }
        ActionButton {
            visible: !form.commit
            glyph: "git-branch"
            tip: qsTr("Choose a local branch")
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
        text: form.submitted ? qsTr("Working…")
            : form.stale ? qsTr("Staged changes or the commit target changed. Close this dialog and review again.") : form.repo.error
        color: form.submitted ? T.muted : T.red
        wrapMode: Text.Wrap
        maximumLineCount: 4
        elide: Text.ElideRight
        size: 12
    }
    RowLayout {
        Layout.fillWidth: true
        Item { Layout.fillWidth: true }
        ActionButton { text: qsTr("Close"); onClicked: form.dialog.close() }
        ActionButton {
            id: submit
            objectName: "performGit"
            variant: "primary"
            implicitHeight: 34
            text: form.commit ? qsTr("Sign and commit") : form.existing ? qsTr("Create worktree") : qsTr("Create branch and worktree")
            enabled: !form.repo.busy && !form.stale && !!input.text.trim()
                     && (form.commit ? !!form.staged.length : form.repo.branch !== input.text.trim())
            onClicked: form.apply()
        }
    }
}
