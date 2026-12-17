#include "CodexSession.h"

#include <QDir>
#include <QFileInfo>
#include <QJsonDocument>
#include <QRegularExpression>
#include <QStandardPaths>
#include <QThread>

namespace relay {
namespace {

bool isFilesystemPath(const QString &path)
{
    // Qt also treats resource names beginning with ':' as absolute.
    return !path.isEmpty() && path.size() <= 32768 && !path.contains(QChar::Null)
        && !path.startsWith(':') && QDir::isAbsolutePath(path);
}

QString findCodex()
{
#ifdef Q_OS_WIN
    return QStandardPaths::findExecutable("codex.exe");
#else
    const auto path = QStandardPaths::findExecutable("codex");
    if (!path.isEmpty())
        return path;
    // Desktop launchers may not see the user's interactive shell PATH.
    const QDir home = QDir::home();
    const QStringList paths{home.filePath(".local/bin"), home.filePath(".cargo/bin"),
                            "/opt/homebrew/bin", "/usr/local/bin"};
    return QStandardPaths::findExecutable("codex", paths);
#endif
}

} // namespace

CodexSession::CodexSession(int timeoutMs) : m_timeoutMs(timeoutMs)
{
    m_timer.setSingleShot(true);
    connect(&m_timer, &QTimer::timeout, this, [this] {
        if (m_state.phase == Phase::Stopping)
            m_server.kill();
        else
            fail(Issue::StartupTimeout);
    });

    connect(&m_server, &JsonLineProcess::started, this, &CodexSession::initialize);
    connect(&m_server, &JsonLineProcess::lineReceived, this, [this](const QByteArray &line) {
        if (m_state.phase == Phase::Initializing || m_state.phase == Phase::Ready)
            m_rpc.receiveLine(line);
    });
    connect(&m_server, &JsonLineProcess::lineRejected, this, [this](JsonLineReader::Error reason) {
        diagnose(reason == JsonLineReader::Error::LineTooLong ? Diagnostic::Oversized
                                                             : Diagnostic::Truncated);
    });
    m_diagnosticsTimer.setSingleShot(true);
    connect(&m_diagnosticsTimer, &QTimer::timeout, this, [this] { emit stateChanged(m_state); });
    connect(&m_server, &JsonLineProcess::standardErrorRead, this,
            [this](qint64 bytes) { diagnose(Diagnostic::Stderr, bytes); });
    connect(&m_server, &JsonLineProcess::processError, this, [this](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart && m_state.phase == Phase::Stopping)
            completeStop();
        else
            fail(Issue::Communication);
    });
    connect(&m_server, &JsonLineProcess::finished, this, [this](int code, QProcess::ExitStatus status) {
        if (m_state.phase == Phase::Stopping)
            completeStop();
        else if (status == QProcess::CrashExit)
            fail(Issue::Crashed);
        else {
            m_state.exitCode = code;
            fail(Issue::Exited);
        }
    });
    connect(&m_rpc, &AppServerRpc::outbound, this, &CodexSession::send);
    connect(&m_turn, &TurnStream::updated, this, &CodexSession::turnUpdated);
    connect(&m_turn, &TurnStream::unknownItem, this, [this] { diagnose(Diagnostic::UnknownItem); });
    connect(&m_turn, &TurnStream::invalidMessage, this,
            [this] { diagnose(Diagnostic::InvalidTurn); });
    connect(&m_rpc, &AppServerRpc::failed, this, [this](const QString &method, AppServerRpc::Failure reason) {
        const bool timeout = reason == AppServerRpc::Failure::Timeout;
        if (method == "initialize")
            fail(timeout ? Issue::InitializeTimeout : Issue::InitializeRejected);
        else
            fail(timeout ? Issue::AccountTimeout : Issue::AccountRejected);
    });
    connect(&m_rpc, &AppServerRpc::approvalLimitReached, this, [this] {
        emit approvalRaised(m_state.connection, Issue::ApprovalLimit, {});
        fail(Issue::ApprovalLimit);
    });
    connect(&m_rpc, &AppServerRpc::invalidJson, this,
            [this] { diagnose(Diagnostic::InvalidJson); });
    connect(&m_rpc, &AppServerRpc::invalidMessage, this,
            [this] { diagnose(Diagnostic::InvalidRpc); });
    connect(&m_rpc, &AppServerRpc::notification, this,
            [this](const QString &method, const QJsonObject &params) {
                if (method == "configWarning" && !m_state.configWarning) {
                    m_state.configWarning = true;
                    emit stateChanged(m_state);
                } else if (method == "account/updated") {
                    accountUpdated(params.value("authMode"));
                } else if (method == "thread/settings/updated") {
                    threadSettingsUpdated(params);
                } else if (method == "thread/closed") {
                    threadClosed(params.value("threadId").toString());
                }
            });
}

void CodexSession::send(const QJsonObject &message, const std::optional<ApprovalOrigin> &denial)
{
    if (!m_server.send(QJsonDocument(message).toJson(QJsonDocument::Compact))) {
        if (denial)
            emit approvalRaised(m_state.connection, Issue::DenialNotSent, *denial);
        fail(denial ? Issue::DenialNotSent : Issue::WriteFailed);
    } else if (denial) {
        emit approvalRaised(m_state.connection, Issue::Declined, *denial);
    }
}

void CodexSession::diagnose(Diagnostic code, quint64 bytes)
{
    // Publish the first occurrence promptly, coalesce repeated input on the worker.
    if (m_state.diagnostics.record(code, bytes) == 1)
        emit stateChanged(m_state);
    else if (!m_diagnosticsTimer.isActive())
        m_diagnosticsTimer.start(100);
}

void CodexSession::setupProbe()
{
    m_probe = new QProcess(this);
    m_probe->setStandardInputFile(QProcess::nullDevice());
    m_probe->setStandardErrorFile(QProcess::nullDevice());
    connect(m_probe, &QProcess::readyReadStandardOutput, this, [this] {
        if (m_probe->bytesAvailable() > 4096)
            fail(Issue::ProbeOutput);
    });
    connect(m_probe, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart)
            return;
        if (m_state.phase == Phase::Stopping)
            completeStop();
        else
            fail(Issue::ProbeFailed);
    });
    connect(m_probe, &QProcess::finished, this, &CodexSession::probeFinished);
}

void CodexSession::execute(const Command &command)
{
    if (!m_quitting)
        std::visit([this](const auto &request) { handle(request); }, command);
}

void CodexSession::handle(const Connect &command)
{
    m_override = command.executable;
    m_requested = command.connection;
    stop();
}

void CodexSession::launch()
{
    m_state = {};
    m_diagnosticsTimer.stop();
    m_state.connection = m_requested;
    m_state.phase = Phase::Probing;
    m_state.executable = m_override.isEmpty() ? findCodex() : m_override;
    const QFileInfo file(m_state.executable);
    if (m_state.executable.isEmpty()) {
        fail(Issue::NotFound);
        return;
    }
    if (!file.isAbsolute() || !file.isFile() || !file.isExecutable()) {
        fail(Issue::NotExecutable);
        return;
    }
    m_timer.start(m_timeoutMs);
    if (!m_probe)
        setupProbe();
    m_probe->start(m_state.executable, {"--version"}, QIODevice::ReadOnly);
    emit stateChanged(m_state);
}

void CodexSession::probeFinished(int code, QProcess::ExitStatus status)
{
    if (m_state.phase == Phase::Stopping) {
        completeStop();
        return;
    }

    static const QRegularExpression versionPattern(
        R"(^codex(?:-cli)?\s+(\d+\.\d+\.\d+(?:[-+][\w.+-]+)?)$)");
    const auto output = QString::fromUtf8(m_probe->readAllStandardOutput()).trimmed();
    const auto match = versionPattern.match(output);
    if (status != QProcess::NormalExit || code != 0 || !match.hasMatch()) {
        fail(Issue::BadVersion);
        return;
    }

    m_state.version = match.captured(1);
    m_state.phase = Phase::Starting;
    m_timer.start(m_timeoutMs);
    if (!m_server.start(m_state.executable, {"app-server", "--stdio"}))
        fail(Issue::StillRunning);
    emit stateChanged(m_state);
}

void CodexSession::initialize()
{
    if (m_state.phase != Phase::Starting)
        return;
    m_timer.stop();
    m_state.phase = Phase::Initializing;
    const QJsonObject client{{"name", "relay"}, {"title", "Relay"}, {"version", "0.1.0-dev"}};
    m_rpc.request("initialize", {{"clientInfo", client}}, m_timeoutMs,
                  [this](const QJsonObject &result) {
                      const auto home = result.value("codexHome").toString();
                      if (!isFilesystemPath(home)) {
                          fail(Issue::MissingHome);
                          return;
                      }
                      m_state.home = home;
                      emit stateChanged(m_state);
                      m_rpc.notify("initialized");
                      if (m_state.phase == Phase::Initializing) {
                          m_accountReads.begin();
                          readAccount();
                      }
                  });
}

void CodexSession::AccountReads::begin()
{
    m_last = Read::Initial;
    m_pending = true;
}

bool CodexSession::AccountReads::updated(const QJsonValue &mode)
{
    if (m_last == Read::Idle)
        return false;

    // A peer can echo updates on either side of a reply. Allow one refresh
    // and one catch-up for a changed mode throughout the same burst.
    const bool inBurst = m_pending || !m_echoWindow.hasExpired();
    if (inBurst) {
        if (m_last == Read::CatchUp)
            return false;
        // A plan-only update can start a refresh. It cannot replace a
        // queued mode or spend the catch-up reserved for a mode change.
        if (mode.isUndefined() && (m_queuedMode || m_last == Read::Refresh))
            return false;
        if (m_last == Read::Refresh && !m_queuedMode && mode == m_mode)
            return false;
    }

    // Undefined means no mode was supplied. Explicit null reports sign-out.
    if (m_pending) {
        m_queuedMode = mode;
        return false;
    }
    m_mode = mode;
    m_last = inBurst ? Read::CatchUp : Read::Refresh;
    m_pending = true;
    return true;
}

bool CodexSession::AccountReads::completed(const QJsonValue &confirmedMode)
{
    // When the triggering update omitted authMode, this reply establishes
    // the mode for echoes both queued before it and arriving just after it.
    if (m_last == Read::Refresh && m_mode.isUndefined() && !confirmedMode.isUndefined()) {
        m_mode = confirmedMode;
        if (m_queuedMode && *m_queuedMode == m_mode)
            m_queuedMode.reset();
    }
    if (m_last != Read::Initial)
        m_echoWindow.setRemainingTime(250);
    m_pending = m_queuedMode.has_value();
    if (m_pending) {
        m_mode = *m_queuedMode;
        m_queuedMode.reset();
        m_last = m_last == Read::Initial ? Read::Refresh : Read::CatchUp;
    }
    return m_pending;
}

void CodexSession::accountUpdated(const QJsonValue &mode)
{
    if (m_accountReads.updated(mode)) {
        readAccount();
    } else if (mode.isNull()) {
        // Even when the burst budget is spent, a sign-out supersedes any
        // authenticated reply from a read that started before this update.
        m_signedOutSinceRead = true;
        if (m_requiresAuth && m_state.accountReady) {
            m_state.accountReady = false;
            m_state.account = Account::SignedOut;
            emit stateChanged(m_state);
        }
    }
}

void CodexSession::readAccount()
{
    m_signedOutSinceRead = false;
    if (m_state.account != Account::Checking) {
        m_state.accountReady = false;
        m_state.account = Account::Checking;
        emit stateChanged(m_state);
    }
    m_rpc.request("account/read", {{"refreshToken", false}}, m_timeoutMs,
                  [this](const QJsonObject &result) { accountReceived(result); });
}

void CodexSession::accountReceived(const QJsonObject &result)
{
    const auto account = result.value("account");
    const auto requiresAuth = result.value("requiresOpenaiAuth");
    if (!requiresAuth.isBool()
        || (!account.isObject() && !account.isNull() && !account.isUndefined())) {
        fail(Issue::InvalidAccount);
        return;
    }
    const auto type = account.toObject().value("type").toString();
    m_requiresAuth = requiresAuth.toBool();
    bool recognized = true;
    QJsonValue confirmedMode(QJsonValue::Undefined);
    if (!account.isObject() && m_requiresAuth) {
        // account/read permits both a missing account and an explicit null.
        m_state.account = Account::SignedOut;
        recognized = false;
        confirmedMode = QJsonValue::Null;
    } else if (!account.isObject()) {
        m_state.account = Account::NotRequired;
    } else if (type == "chatgpt") {
        m_state.account = Account::ChatGPT;
        confirmedMode = "chatgpt";
    } else if (type == "apiKey") {
        m_state.account = Account::ApiKey;
        confirmedMode = "apikey";
    } else if (type == "amazonBedrock") {
        m_state.account = Account::Bedrock;
    } else if (type == "gcp") {
        m_state.account = Account::Google;
    } else {
        m_state.account = Account::Unknown;
        recognized = false;
    }
    const bool readAgain = m_accountReads.completed(confirmedMode);
    // A refresh can replace credentials without changing the displayed account type.
    ++m_state.accountRevision;
    // Do not briefly enable sending between a refresh and its catch-up.
    m_state.accountReady = !readAgain && (!m_requiresAuth || (recognized && !m_signedOutSinceRead));
    if (!readAgain && m_requiresAuth && m_signedOutSinceRead)
        m_state.account = Account::SignedOut;
    m_state.phase = Phase::Ready;
    emit stateChanged(m_state);
    if (readAgain)
        readAccount();
}

void CodexSession::handle(const OpenProject &command)
{
    const auto &[connection, request, path] = command;
    if (connection != m_state.connection || !m_state.actions(m_pendingStart.has_value(), m_turn.phase()).canOpenProject)
        return;
    const QFileInfo folder(path);
    if (!isFilesystemPath(path) || !folder.isDir() || !folder.isReadable()) {
        finishStart(request, Issue::UnreadableFolder);
        return;
    }

    m_pendingStart.emplace();
    m_pendingStart->activeSettings = m_state.thread;
    const QJsonObject params{{"cwd", path}, {"sandbox", "read-only"}, {"approvalPolicy", "never"}};
    m_rpc.request("thread/start", params, m_timeoutMs,
                  [this, request](const QJsonObject &result) { threadReceived(request, result); },
                  [this, request](AppServerRpc::Failure reason) {
                      finishStart(request, reason == AppServerRpc::Failure::Timeout
                              ? Issue::StartTimeout
                              : Issue::StartRejected);
                  });
}

void CodexSession::threadSettingsUpdated(const QJsonObject &params)
{
    const auto id = params.value("threadId").toString();
    if (id != m_state.thread.id)
        return;
    const auto settings = params.value("threadSettings").toObject();
    const auto cwd = settings.value("cwd");
    const bool hasModel = settings.contains("modelProvider") || settings.contains("model");
    // A partial update may omit the folder or the provider/model pair.
    auto next = m_pendingStart ? m_pendingStart->activeSettings : m_state.thread;
    if (!cwd.isUndefined())
        next.cwd = cwd.toString();
    if (hasModel) {
        next.modelProvider = settings.value("modelProvider").toString();
        next.modelName = settings.value("model").toString();
    }
    if ((cwd.isUndefined() && !hasModel) || !isFilesystemPath(next.cwd)
        || !AppServerRpc::isIdentifier(next.modelProvider)
        || (hasModel && !AppServerRpc::isIdentifier(*next.modelName))) {
        diagnose(Diagnostic::InvalidThreadSettings);
        return;
    }
    // Until the start reply identifies the new chat, a settings update for
    // the old ID could belong to either side of a failed switch.
    if (m_pendingStart) {
        m_pendingStart->activeSettings = next;
    } else if (applyThreadSettings(next)) {
        emit stateChanged(m_state);
    }
}

bool CodexSession::applyThreadSettings(const Chat &settings)
{
    // Discard staged changes if the original chat closed or the switch succeeded.
    if (settings.id != m_state.thread.id || settings == m_state.thread
        || m_state.threadStatus == ThreadStatus::ConflictingSettings)
        return false;
    if (m_state.threadStatus == ThreadStatus::Normal) {
        m_state.thread = settings;
    } else {
        // Once two starts share an ID, we cannot attribute a changed destination
        // to the displayed transcript, even if the update arrived after the reply.
        m_state.threadStatus = ThreadStatus::ConflictingSettings;
        m_state.threadError = Issue::ConflictingSettings;
    }
    return true;
}

void CodexSession::threadClosed(const QString &id)
{
    // The new chat's ID is unknown until the matching start reply arrives.
    // Keep at most 512 KiB of validated UTF-16 IDs for this request.
    if (m_pendingStart) {
        auto &closed = m_pendingStart->closedIds;
        if (closed.size() < PendingStart::MaxClosedIds)
            closed.insert(id);
        else if (!closed.contains(id))
            m_pendingStart->overflowed = true;
    }
    if (id != m_state.thread.id)
        return;
    m_turn.reset();
    m_state.thread = {};
    m_state.threadError = Issue::Closed;
    emit stateChanged(m_state);
}

void CodexSession::threadReceived(quint64 request, const QJsonObject &result)
{
    // Only the matched reply establishes the active thread. A thread/started
    // notification can arrive on either side of it or belong to another chat.
    const auto model = result.value("model").toString();
    const Chat next{result.value("thread").toObject().value("id").toString(),
                    result.value("cwd").toString(), result.value("modelProvider").toString(),
                    AppServerRpc::isIdentifier(model) ? std::optional(model) : std::nullopt, request};
    const bool validId = AppServerRpc::isIdentifier(next.id);
    if (validId && next.id == m_state.thread.id && m_state.threadStatus == ThreadStatus::Normal)
        m_state.threadStatus = ThreadStatus::ReusedId;
    if (validId && m_pendingStart->closedIds.contains(next.id)) {
        finishStart(request, Issue::ClosedDuringStart);
        return;
    }
    const bool overflowed = validId && m_pendingStart->overflowed;
    if (overflowed || !validId || !isFilesystemPath(next.cwd)
        || !AppServerRpc::isIdentifier(next.modelProvider)) {
        // A successful start can subscribe us even if we cannot select the chat.
        finishStart(request, overflowed ? Issue::UnverifiedStart : Issue::IncompleteStart);
        if (validId && next.id != m_state.thread.id)
            unsubscribe(next.id, UnsubscribeTarget::Unused);
        return;
    }
    const auto previous = m_state.thread.id;
    if (next.id == previous) {
        finishStart(request, Issue::ReusedId);
        return;
    }
    m_turn.reset();
    m_state.thread = next;
    m_state.threadStatus = ThreadStatus::Normal;
    finishStart(request);
    if (!previous.isEmpty())
        unsubscribe(previous, UnsubscribeTarget::Previous);
}

void CodexSession::finishStart(quint64 request, Issue error)
{
    m_state.threadError = error;
    if (m_pendingStart)
        applyThreadSettings(m_pendingStart->activeSettings);
    m_pendingStart.reset();
    m_state.completedStart = request;
    emit stateChanged(m_state);
}

void CodexSession::unsubscribe(const QString &threadId, UnsubscribeTarget target)
{
    const auto unconfirmed = [this, target] {
        if (target == UnsubscribeTarget::Unused)
            diagnose(Diagnostic::UnsubscribeUnused);
        else
            diagnose(Diagnostic::UnsubscribePrevious);
    };
    m_rpc.request("thread/unsubscribe", {{"threadId", threadId}}, m_timeoutMs,
                  [unconfirmed](const QJsonObject &result) {
                      const auto status = result.value("status");
                      if (status != "unsubscribed" && status != "notSubscribed" && status != "notLoaded")
                          unconfirmed();
                  },
                  [unconfirmed](AppServerRpc::Failure) { unconfirmed(); });
}

void CodexSession::handle(const SendMessage &message)
{
    const auto issue = checkSubmission(m_state, message, m_pendingStart.has_value(), m_turn.phase());
    if (issue != Issue::None) {
        emit turnUpdated({{sourceOf(message), {}, TurnStatus::Failed, 1, {}},
                          TurnUpdate::Kind::Finished, {}, issue});
        return;
    }
    m_turn.start(sourceOf(message), message.text, m_timeoutMs);
}

void CodexSession::fail(Issue issue)
{
    if (m_state.phase == Phase::Stopping || m_state.phase == Phase::Idle)
        return;
    m_state.error = issue;
    stop();
}

void CodexSession::shutdown()
{
    m_quitting = true;
    stop();
}

void CodexSession::stop()
{
    if (m_state.phase == Phase::Stopping)
        return;
    m_state.phase = Phase::Stopping;
    m_timer.stop();
    m_rpc.reset();
    m_turn.reset();
    m_accountReads = {};
    m_pendingStart.reset();
    m_state.account = Account::Checking;
    m_state.thread = {};
    m_state.threadError = Issue::None;
    if (m_probe && m_probe->state() != QProcess::NotRunning) {
        m_probe->kill();
    } else if (m_server.isActive()) {
        m_server.closeInput();
        m_timer.start(1500);
    } else {
        completeStop();
        return;
    }
    emit stateChanged(m_state);
}

void CodexSession::completeStop()
{
    m_timer.stop();
    m_state.phase = Phase::Idle;
    if (m_quitting)
        thread()->quit();
    else if (m_requested != m_state.connection)
        launch();
    else
        emit stateChanged(m_state);
}

} // namespace relay
