import QtCore
import QtQuick
import QtQuick.Dialogs as Dialogs
import QtTest
import "../qml"

TestCase {
    name: "Window"
    when: windowShown

    Component {
        id: executablePicker
        ExecutablePicker {}
    }

    Component {
        id: folderPicker
        FolderPicker {}
    }

    Component {
        id: main
        Main {
            connection: QtObject {
                property bool connecting: false
                property bool connected: false
                property bool automatic: true
                property string version
                property string account
                property string codexHome
                property string executable
                property string connectionIssue
                property string composerStatus: "Codex is not connected"
                property bool startingThread: false
                property string workingDirectory
                property string projectName
                property string modelProvider
                property string modelName
                property string workspaceIssue
                property bool noticeError: false
                property ListModel messages: ListModel {
                    property bool historyTrimmed: false
                }
                property bool accountReady: false
                property bool sending: false
                property bool turnActive: false
                property int maxMessageLength: 131072
                property int submitCount: 0
                property string submitted
                readonly property bool canOpenProject: connected && !startingThread && !turnActive
                readonly property bool canSend: connected && accountReady && workingDirectory.length > 0 && !startingThread && !turnActive
                signal messageAccepted

                function sendMessage(text) {
                    if (!canSend)
                        return false;
                    submitCount++;
                    submitted = text;
                    turnActive = true;
                    sending = true;
                    return true;
                }

                function addMessage(fromUser, body) {
                    messages.append({fromUser: fromUser, body: body, continuation: false, hasMore: false});
                }

                function acceptMessage() {
                    addMessage(true, submitted);
                    sending = false;
                    messageAccepted();
                }
                property string approvalText
                property int retries: 0
                property int pickerRequests: 0
                property int folderRequests: 0

                function chooseExecutable() {
                    pickerRequests++;
                }
                function chooseFolder() {
                    folderRequests++;
                }
                function pressDismiss() {}
                function cancelDismiss() {}
                function dismissApprovalNotice() {
                    approvalText = "";
                    return true;
                }
                function retry() {
                    retries++;
                }
                function useAutomatic() {
                    automatic = true;
                }
            }
        }
    }

    property var connection
    property var window
    property var editor
    property var sidebar
    property var toggle

    function init() {
        failOnWarning(/.*/);
        window = createTemporaryObject(main, null, {
            width: 1100,
            height: 720
        });
        verify(window);
        connection = window.connection;
        editor = findChild(window, "draft");
        sidebar = findChild(window, "projectSidebar");
        toggle = findChild(window, "toggleSidebar");
        tryCompare(window, "active", true);
        tryCompare(editor, "activeFocus", true);
    }

    function test_executablePicker() {
        const picker = createTemporaryObject(executablePicker, null, {
            parentWindow: window,
            currentFolder: StandardPaths.writableLocation(StandardPaths.TempLocation)
        });
        verify(picker);
        compare(picker.fileMode, Dialogs.FileDialog.OpenFile);
        verify(picker.options & Dialogs.FileDialog.DontResolveSymlinks);
        let accepts = 0;
        picker.accepted.connect(() => accepts++);
        picker.open();
        tryCompare(picker, "visible", true);
        picker.reject();
        tryCompare(picker, "visible", false);
        compare(accepts, 0);
    }

    function test_folderPicker_data() {
        return [{tag: "cancel", accept: false}, {tag: "accept", accept: true}];
    }

    function test_folderPicker(data) {
        const folder = StandardPaths.locate(StandardPaths.TempLocation, "中文 项目", StandardPaths.LocateDirectory);
        verify(folder.toString().length > 0);
        const picker = createTemporaryObject(folderPicker, null, {
            parentWindow: window,
            currentFolder: StandardPaths.writableLocation(StandardPaths.TempLocation)
        });
        verify(picker);
        editor.insert(0, "保留草稿");
        editor.cursorPosition = 2;
        let selected = "";
        picker.accepted.connect(() => selected = picker.selectedFolder.toString());
        picker.open();
        tryCompare(picker, "visible", true);
        tryCompare(editor, "activeFocus", false);
        picker.selectedFolder = folder;
        if (data.accept) {
            picker.accept();
        } else {
            picker.reject();
        }
        tryCompare(picker, "visible", false);
        compare(selected, data.accept ? folder.toString() : "");
        tryCompare(editor, "activeFocus", true);
        compare(editor.cursorPosition, 2);
        compare(editor.text, "保留草稿");
    }

    function test_sidebarActions_data() {
        return [{tag: "wide", width: 1100, height: 720}, {tag: "compact", width: 520, height: 360}];
    }

    function test_sidebarActions(data) {
        window.width = data.width;
        window.height = data.height;
        tryCompare(window.contentItem, "width", data.width);
        tryCompare(window.contentItem, "height", data.height);
        tryCompare(sidebar, "visible", !window.compact);
        if (!sidebar.visible)
            mouseClick(toggle);
        connection.connected = true;
        verify(waitForPolish(window));
        const heading = findChild(sidebar, "projectsHeading");
        const add = findChild(sidebar, "newProject");
        const codex = findChild(sidebar, "connectionButton");
        verify(add.visible && codex.visible);
        compare(add.text, "New project");
        verify(add.icon.source.toString().endsWith("/plus.svg"));
        const center = add.mapToItem(heading, add.width / 2, add.height / 2);
        verify(center.x > heading.width && center.y >= 0 && center.y <= heading.height);
        verify(add.mapToItem(sidebar, add.width, 0).x <= sidebar.width);
        compare(codex.text, "Codex");
        const footer = codex.mapToItem(sidebar, 0, codex.height);
        verify(footer.x >= 0 && footer.x + codex.width <= sidebar.width);
        verify(footer.y <= sidebar.height && footer.y >= sidebar.height - 16);
        verify(!findChild(window, "projectHeader").visible);
        mouseClick(add);
        compare(connection.folderRequests, 1);
        mouseClick(toggle);
        verify(!add.visible && !codex.visible);
        keySequence("Ctrl+O");
        tryCompare(connection, "folderRequests", 2);
        verify(!sidebar.visible);
        verify(editor.activeFocus);
        connection.startingThread = true;
        verify(findChild(window, "projectHeader").visible);
        keySequence("Ctrl+O");
        compare(connection.folderRequests, 2);
        connection.startingThread = false;
        connection.projectName = "Project";
        connection.workingDirectory = "/work/Project";
        verify(findChild(window, "workingDirectory").visible);
        verify(!sidebar.visible);
    }

    function test_startThreadKeepsDraft() {
        const button = findChild(sidebar, "newProject");
        const error = findChild(window, "threadError");
        const cwd = findChild(window, "workingDirectory");
        verify(!button.enabled);
        editor.insert(0, "草稿\n第二行");
        editor.cursorPosition = 1;
        connection.connected = true;
        mouseClick(button);
        compare(connection.folderRequests, 1);
        connection.startingThread = true;
        verify(!button.enabled);
        keySequence("Ctrl+O");
        compare(connection.folderRequests, 1);
        verify(!cwd.visible);
        verify(editor.activeFocus);
        keyClick(Qt.Key_X);
        connection.startingThread = false;
        connection.workspaceIssue = "Codex rejected thread/start.";
        verify(error.visible);
        compare(error.text, connection.workspaceIssue);
        verify(editor.activeFocus);
        keyClick(Qt.Key_Y);
        compare(editor.text, "草xy稿\n第二行");
        keySequence("Ctrl+O");
        tryCompare(connection, "folderRequests", 2);
        connection.workspaceIssue = "";
        connection.projectName = "<b>中文 项目</b>";
        connection.workingDirectory = "/test data/" + connection.projectName;
        verify(!error.visible);
        verify(cwd.visible);
        compare(cwd.text, connection.workingDirectory);
        compare(cwd.textFormat, Text.PlainText);
        compare(findChild(window, "currentProject").text, connection.projectName);
        verify(editor.activeFocus);
        keyClick(Qt.Key_Z);
        compare(editor.text, "草xyz稿\n第二行");
        verify(!findChild(window, "send").enabled);
        mouseClick(findChild(window, "connectionButton"));
        tryCompare(findChild(window, "connectionDetails"), "opened", true);
        compare(findChild(window, "connectionFolder").value, connection.workingDirectory);
    }

    function test_compactWorkspaceNotice() {
        window.dark = true;
        window.width = window.minimumWidth;
        window.height = window.minimumHeight;
        tryCompare(sidebar, "visible", false);
        mouseClick(toggle);
        connection.connected = true;
        connection.account = "OpenAI sign-in not required";
        connection.projectName = "中文 folder".repeat(8);
        connection.workingDirectory = "/some path/".repeat(12) + connection.projectName;
        const header = findChild(window, "projectHeader");
        const notice = findChild(window, "approvalNotice");
        const draft = "多行内容\n".repeat(30);
        editor.insert(0, draft);
        editor.cursorPosition = 2;
        connection.workspaceIssue = "Codex couldn't start a chat. Check the folder and Codex settings.";
        connection.approvalText = "Relay declined a request from Codex. Approvals are unavailable.";
        verify(waitForPolish(window));
        verify(notice.visible && notice.text.includes("declined"));
        verify(editor.activeFocus);
        verify(findChild(window, "workingDirectory").truncated);
        const error = findChild(window, "threadError");
        const composer = findChild(window, "composer");
        verify(error.mapToItem(header, 0, 0).y >= header.height);
        verify(notice.mapToItem(composer, 0, notice.height).y <= 0);
        verify(composer.mapToItem(window.contentItem, 0, composer.height).y <= window.height);
        const dismiss = findChild(window, "dismissApproval");
        compare(dismiss.palette.buttonText, window.palette.windowText);
        mouseClick(dismiss);
        verify(!notice.visible);
        verify(error.visible);
        verify(editor.activeFocus);
        compare(editor.cursorPosition, 2);
        compare(editor.text, draft);
    }

    function test_unsentDenial() {
        const notice = findChild(window, "approvalNotice");
        editor.insert(0, "保留草稿");
        editor.cursorPosition = 2;
        connection.connectionIssue = "The denial was not sent to Codex. Relay disconnected.";
        connection.approvalText = connection.connectionIssue;
        connection.noticeError = true;
        verify(waitForPolish(window));
        verify(notice.visible);
        compare(notice.text, connection.connectionIssue);
        verify(editor.activeFocus);
        mouseClick(findChild(window, "dismissApproval"));
        verify(!notice.visible);
        verify(editor.activeFocus);
        compare(editor.cursorPosition, 2);
        compare(editor.text, "保留草稿");
    }

    function test_connectionTheme() {
        const button = findChild(sidebar, "connectionButton");
        const dot = findChild(button, "connectionIndicator");
        const draft = findChild(window, "draftStatus");
        window.dark = false;
        const lightWindow = window.palette.window.toString();
        verify(dot.visible && dot.width > 0 && dot.height > 0);
        const offline = dot.color.toString();
        connection.connecting = true;
        connection.composerStatus = "Connecting…";
        const connecting = dot.color.toString();
        verify(connecting !== offline);
        verify(draft.text.includes("Connecting"));
        connection.connecting = false;
        connection.connected = true;
        connection.account = "ChatGPT";
        connection.accountReady = true;
        connection.composerStatus = "Choose a project · ChatGPT";
        const online = dot.color.toString();
        verify(online !== connecting && online !== offline);
        window.dark = true;
        verify(window.palette.window.toString() !== lightWindow);
        verify(dot.color.toString() !== online);
        compare(button.text, "Codex");
        compare(draft.text, "Choose a project · ChatGPT");
        verify(editor.activeFocus);
        window.dark = false;
        compare(window.palette.window.toString(), lightWindow);
        compare(dot.color.toString(), online);
    }

    function test_connectionChangesWhileEditing() {
        const button = findChild(window, "connectionButton");
        const status = findChild(window, "draftStatus");
        keyClick(Qt.Key_A);
        connection.connecting = true;
        compare(button.text, "Codex");
        verify(button.Accessible.description.includes("Connecting"));
        verify(editor.activeFocus);
        keyClick(Qt.Key_B);
        connection.connecting = false;
        connection.connected = true;
        connection.account = "Signed out";
        connection.composerStatus = "Signed out · Sign in with Codex";
        compare(button.text, "Codex");
        verify(button.Accessible.description.includes("Connected"));
        verify(status.text.includes("Signed out"));
        verify(editor.activeFocus);
        keyClick(Qt.Key_C);
        connection.connected = false;
        connection.connectionIssue = "Executable missing";
        compare(button.text, "Codex");
        verify(button.Accessible.description.includes("Offline"));
        verify(editor.activeFocus);
        keyClick(Qt.Key_D);
        compare(editor.text, "abcd");
        verify(!findChild(window, "send").enabled);
    }

    function test_connectionDetails() {
        window.width = window.minimumWidth;
        window.height = window.minimumHeight;
        tryCompare(sidebar, "visible", false);
        mouseClick(toggle);
        connection.automatic = false;
        connection.executable = "/missing/codex";
        connection.connectionIssue = "Executable missing";
        editor.insert(0, "草稿");
        editor.cursorPosition = 1;
        verify(waitForPolish(window));
        mouseClick(findChild(window, "connectionButton"));
        const details = findChild(window, "connectionDetails");
        tryCompare(details, "opened", true);
        verify(waitForPolish(window));
        const issue = findChild(details, "connectionIssue");
        const status = findChild(details, "connectionStatus");
        compare(status.value, "Offline");
        compare(issue.text, connection.connectionIssue);
        mouseClick(findChild(details, "chooseExecutable"));
        compare(connection.pickerRequests, 1);
        const retry = findChild(details, "retryConnection");
        mouseClick(retry);
        compare(connection.retries, 1);
        mouseClick(findChild(details, "useAutomatic"));
        verify(connection.automatic);
        connection.connectionIssue = "";
        connection.connecting = true;
        compare(status.value, "Connecting…");
        verify(!retry.enabled);
        connection.connecting = false;
        connection.connected = true;
        compare(status.value, "Connected");
        connection.account = "ChatGPT";
        connection.version = "0.177.4";
        connection.codexHome = "/中文 folder/".repeat(12);
        compare(findChild(details, "connectionHome").value, connection.codexHome);
        compare(findChild(details, "connectionVersion").value, connection.version);
        verify(!issue.visible);
        connection.connectionIssue = "Skipped invalid JSON from Codex.\nCodex reported a configuration warning.";
        verify(issue.text.includes("JSON"));
        verify(issue.text.includes("configuration warning"));
        verify(waitForPolish(window));
        verify(details.height <= window.height);
        verify(details.width <= window.width);
        mouseClick(findChild(details, "closeConnection"));
        tryCompare(details, "opened", false);
        verify(editor.activeFocus);
        keyClick(Qt.Key_X);
        compare(editor.text, "草x稿");
        verify(!findChild(window, "send").enabled);
    }

    function test_readyForInput() {
        const send = findChild(window, "send");
        compare(editor.text, "");
        verify(sidebar.visible);
        verify(!send.enabled);
        verify(send.Accessible.description.length > 0);

        keyClick(Qt.Key_A);
        keyClick(Qt.Key_Return);
        keyClick(Qt.Key_B);
        compare(editor.text, "a\nb");
        verify(!send.enabled);
    }

    function enableChat() {
        connection.connected = true;
        connection.account = "ChatGPT";
        connection.accountReady = true;
        connection.projectName = "Demo";
        connection.workingDirectory = "/test/Demo";
        connection.modelProvider = "local";
        connection.modelName = "demo-1";
        connection.composerStatus = "Read-only · local / demo-1";
    }

    function test_sendDestination() {
        enableChat();
        const status = findChild(window, "draftStatus");
        compare(status.text, "Read-only · local / demo-1");
        window.width = window.minimumWidth;
        window.height = window.minimumHeight;
        tryCompare(sidebar, "visible", false);
        mouseClick(toggle);
        verify(waitForPolish(window));
        verify(!status.truncated);
        connection.modelProvider = "test-provider".repeat(10);
        connection.modelName = "<b>model</b>".repeat(10);
        connection.composerStatus = "Read-only · " + connection.modelProvider + " / " + connection.modelName;
        verify(waitForPolish(window));
        verify(status.truncated);
        compare(status.textFormat, Text.PlainText);
        mouseClick(findChild(window, "connectionButton"));
        tryCompare(findChild(window, "connectionDetails"), "opened", true);
        compare(findChild(window, "connectionProvider").value, connection.modelProvider);
        compare(findChild(window, "connectionModel").value, connection.modelName);
    }

    function test_send_data() {
        return [{tag: "return", key: Qt.Key_Return}, {tag: "keypad", key: Qt.Key_Enter}, {tag: "button", key: 0}];
    }

    function test_send(data) {
        enableChat();
        const send = findChild(window, "send");
        const timeline = findChild(window, "timeline");
        const add = findChild(sidebar, "newProject");
        editor.insert(0, "  中文");
        keyClick(Qt.Key_Return, Qt.ShiftModifier);
        keyClick(Qt.Key_A);
        const draft = "  中文\na";
        compare(editor.text, draft);
        compare(connection.submitCount, 0);
        verify(send.enabled);
        verify(waitForPolish(window));
        if (data.key)
            keyClick(data.key);
        else
            mouseClick(send);
        compare(connection.submitted, draft);
        verify(!send.enabled && !add.enabled);
        verify(editor.readOnly);
        compare(editor.text, draft);
        keyClick(Qt.Key_Return);
        mouseClick(send);
        keySequence("Ctrl+O");
        compare(connection.folderRequests, 0);
        compare(connection.submitCount, 1);

        connection.acceptMessage();
        compare(editor.text, "");
        verify(!editor.readOnly);
        verify(editor.activeFocus);
        keyClick(Qt.Key_B);
        compare(editor.text, "b");
        verify(!send.enabled);
        connection.addMessage(false, "partial");
        tryCompare(timeline, "count", 2);
        verify(waitForPolish(window));
        const reply = findChild(timeline, "agentMessage");
        verify(reply);
        compare(reply.text, "partial");
        const finalText = "<b>中文</b>\n& final";
        connection.messages.setProperty(1, "body", finalText);
        connection.turnActive = false;
        compare(reply.text, finalText);
        compare(reply.textFormat, TextEdit.PlainText);
        compare(findChild(timeline, "userMessage").text, draft);
        compare(editor.text, "b");
        verify(editor.activeFocus && send.enabled && add.enabled);
        keyClick(Qt.Key_Return);
        compare(connection.submitted, "b");
        compare(connection.submitCount, 2);
    }

    function test_rejectedDraft() {
        enableChat();
        const send = findChild(window, "send");
        editor.insert(0, "  \n");
        verify(!send.enabled);
        editor.insert(0, "保留");
        connection.maxMessageLength = 4;
        verify(!send.enabled);
        verify(findChild(window, "draftStatus").text.includes("too long"));
        connection.maxMessageLength = 5;
        verify(send.enabled);
        connection.startingThread = true;
        verify(!send.enabled);
        connection.startingThread = false;
        connection.accountReady = false;
        verify(!send.enabled);
        connection.accountReady = true;
        editor.cursorPosition = 1;
        keyClick(Qt.Key_Return);
        connection.sending = false;
        connection.turnActive = false;
        connection.workspaceIssue = "Rejected";
        compare(findChild(window, "threadError").text, "Rejected");
        compare(editor.text, "保留  \n");
        compare(editor.cursorPosition, 1);
        verify(editor.activeFocus && send.enabled);
        compare(connection.messages.count, 0);
    }

    function test_promptUndoAfterSwitch() {
        enableChat();
        keyClick(Qt.Key_A);
        keyClick(Qt.Key_Return);
        connection.acceptMessage();
        connection.turnActive = false;
        connection.messages.clear();
        connection.workingDirectory = "/test/Other";
        keyClick(Qt.Key_B);
        keySequence("Ctrl+Z");
        compare(editor.text, "");
        keySequence("Ctrl+Z");
        compare(editor.text, "");
        verify(!editor.canUndo);
        keySequence("Ctrl+Shift+Z");
        compare(editor.text, "b");
    }

    function test_readEarlierMessages_data() {
        return [{tag: "streaming", sending: false}, {tag: "awaiting confirmation", sending: true}];
    }

    function test_trimmedHistoryNotice() {
        enableChat();
        connection.addMessage(true, "next prompt");
        const timeline = findChild(window, "timeline");
        verify(!timeline.headerItem);
        connection.messages.historyTrimmed = true;
        tryVerify(() => timeline.headerItem && timeline.headerItem.visible && timeline.headerItem.height > 0);
        connection.messages.clear();
        connection.messages.historyTrimmed = false;
        connection.addMessage(true, "new chat");
        tryVerify(() => !timeline.headerItem);
    }

    function test_replyAboveReadingPosition_data() {
        return [{tag: "height correction", change: "height"},
                {tag: "block count correction", change: "blocks"},
                {tag: "item order correction", change: "order"},
                {tag: "unchanged total height", change: "swap"}];
    }

    function test_replyAboveReadingPosition(data) {
        enableChat();
        const timeline = findChild(window, "timeline");
        connection.addMessage(true, "prompt");
        connection.addMessage(false, "partial\n".repeat(12));
        connection.addMessage(false, "second");
        for (let i = 3; i < 12; ++i)
            connection.addMessage(false, "text " + i);
        tryVerify(() => timeline.count === 12 && timeline.contentHeight > timeline.height && timeline.atYEnd);
        mouseWheel(timeline, 40, 40, 0, 240);
        tryVerify(() => !timeline.moving && !timeline.following);
        timeline.positionViewAtIndex(3, ListView.Beginning);
        timeline.contentY = timeline.itemAtIndex(3).y + 13;
        verify(waitForPolish(window));
        compare(timeline.indexAt(1, timeline.contentY), 3);
        const messages = connection.messages;
        for (const grow of [true, false]) {
            let expected = 3;
            if (data.change === "height") {
                messages.setProperty(1, "body", "corrected\n".repeat(grow ? 47 : 6));
            } else if (data.change === "blocks") {
                if (grow) {
                    messages.insert(2, {fromUser: false, body: "new\n".repeat(40), continuation: true, hasMore: false});
                    expected = 4;
                } else {
                    messages.remove(2);
                }
            } else if (data.change === "order") {
                messages.move(grow ? 5 : 1, grow ? 1 : 5, 1);
                expected = grow ? 4 : 3;
            } else {
                messages.setProperty(1, "body", "reply\n".repeat(grow ? 3 : 12));
                messages.setProperty(5, "body", grow ? "tail\n".repeat(9) : "text 5");
            }
            verify(waitForPolish(window));
            tryVerify(() => timeline.indexAt(1, timeline.contentY) === expected);
            compare(timeline.itemAtIndex(expected).body, "text 3");
            compare(timeline.itemAtIndex(expected).y - timeline.contentY, -13);
            verify(!timeline.following);
        }
        mouseClick(findChild(timeline, "latest"));
        tryCompare(timeline, "atYEnd", true);
    }

    function test_followReusedTail() {
        const timeline = findChild(window, "timeline");
        timeline.following = false;
        const model = connection.messages;
        connection.addMessage(true, "prompt");
        for (let i = 1; i < 20; ++i)
            model.append({fromUser: false, body: "0123456789abcde\n".repeat(128),
                          continuation: i > 1, hasMore: true});
        model.append({fromUser: false, body: "end\n", continuation: true, hasMore: false});
        tryCompare(timeline, "count", model.count);

        // Fill the reuse pool with tall blocks before jumping to the short tail.
        for (const i of [5, 10, 15]) {
            timeline.positionViewAtIndex(i, ListView.Beginning);
            verify(waitForPolish(window));
            verify(timeline.itemAtIndex(i).height > timeline.height);
        }
        timeline.following = true;
        timeline.positionViewAtEnd();
        const tail = timeline.itemAtIndex(model.count - 1);
        verify(tail.height > 0 && tail.height < timeline.height);
        verify(waitForPolish(window));
        verify(timeline.atYEnd);
    }

    function test_resizeWhileReading() {
        enableChat();
        const timeline = findChild(window, "timeline");
        for (let i = 0; i < 30; ++i)
            connection.addMessage(false, i + " " + "Reading ".repeat(9));
        tryVerify(() => timeline.contentHeight > timeline.height && timeline.atYEnd);
        mouseWheel(timeline, 40, 40, 0, 240);
        tryVerify(() => !timeline.moving && !timeline.following);
        const first = timeline.indexAt(1, timeline.contentY);
        verify(first > 0);
        const offset = timeline.contentY - timeline.itemAtIndex(first).y;
        const height = timeline.itemAtIndex(first).height;
        for (const width of [820, 1100]) {
            window.width = width;
            tryCompare(window.contentItem, "width", width);
            verify(waitForPolish(window));
            tryVerify(() => timeline.indexAt(1, timeline.contentY) === first);
            const row = timeline.itemAtIndex(first);
            verify(width === 820 ? row.height > height : row.height === height);
            compare(timeline.contentY - row.y, offset);
            verify(!timeline.following);
        }
        mouseClick(findChild(timeline, "latest"));
        tryCompare(timeline, "atYEnd", true);
    }

    function test_readEarlierMessages(data) {
        enableChat();
        window.width = window.minimumWidth;
        window.height = window.minimumHeight;
        const timeline = findChild(window, "timeline");
        const composer = findChild(window, "composer");
        for (let i = 0; i < 24; ++i)
            connection.addMessage(i % 2 === 0, "回复 " + i + " text ".repeat(10));
        tryCompare(timeline, "count", 24);
        tryVerify(() => timeline.visible && timeline.contentHeight > timeline.height && timeline.atYEnd);
        verify(timeline.mapToItem(composer, 0, timeline.height).y <= 0);
        verify(composer.mapToItem(window.contentItem, 0, composer.height).y <= window.height);
        if (data.sending) {
            keyClick(Qt.Key_A);
            keyClick(Qt.Key_Return);
            verify(connection.sending);
        }
        mouseWheel(timeline, 40, 40, 0, 240);
        tryVerify(() => !timeline.atYEnd && !timeline.moving);
        const latest = findChild(timeline, "latest");
        tryCompare(latest, "visible", true);
        const y = timeline.contentY;
        if (data.sending)
            connection.acceptMessage();
        connection.addMessage(false, "More output\n".repeat(22));
        verify(waitForPolish(window));
        verify(!timeline.following);
        compare(timeline.contentY, y);
        mouseClick(latest);
        tryCompare(timeline, "atYEnd", true);
    }

    function test_toggleKeepsEditingPosition() {
        editor.insert(0, "第一行\n第二行");
        editor.cursorPosition = 2;
        mouseClick(toggle);
        verify(!sidebar.visible);
        verify(editor.activeFocus);
        keySequence("Ctrl+B");
        verify(sidebar.visible);
        verify(editor.activeFocus);
        keyClick(Qt.Key_X);
        compare(editor.text, "第一x行\n第二行");
    }

    function test_resizeKeepsEditingPosition() {
        const originalWidth = window.width;
        const originalHeight = window.height;
        editor.insert(0, "第一行\n第二行");
        editor.cursorPosition = 2;

        window.width = window.minimumWidth;
        window.height = window.minimumHeight;
        tryCompare(sidebar, "visible", false);
        verify(waitForPolish(window));
        verify(editor.activeFocus);
        keyClick(Qt.Key_X);
        compare(editor.text, "第一x行\n第二行");

        window.width = originalWidth;
        window.height = originalHeight;
        tryCompare(sidebar, "visible", true);
        verify(waitForPolish(window));
        verify(editor.activeFocus);
        keyClick(Qt.Key_Y);
        compare(editor.text, "第一xy行\n第二行");
    }

    function test_narrowWindow() {
        const text = "多行内容\n".repeat(30);
        editor.insert(0, text);
        window.width = window.minimumWidth;
        window.height = window.minimumHeight;
        tryCompare(sidebar, "visible", false);
        mouseClick(toggle);
        verify(sidebar.visible);
        verify(waitForPolish(window));

        const composer = findChild(window, "composer");
        const position = composer.mapToItem(window.contentItem, 0, 0);
        verify(position.x >= sidebar.width);
        verify(position.y >= 0);
        verify(position.x + composer.width <= window.width);
        verify(position.y + composer.height <= window.height);
        compare(editor.text, text);
        verify(editor.activeFocus);
    }

    function test_resizeRestoresSidebarPreference() {
        mouseClick(toggle);
        verify(!sidebar.visible);
        window.width = window.minimumWidth;
        tryCompare(window.contentItem, "width", window.minimumWidth);
        mouseClick(toggle);
        verify(sidebar.visible);
        window.width = 1100;
        tryCompare(sidebar, "visible", false);
        window.width = window.minimumWidth;
        tryCompare(sidebar, "visible", true);
    }
}
