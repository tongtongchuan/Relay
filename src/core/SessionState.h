#pragma once

#include <QList>
#include <QString>

#include <optional>
#include <variant>

namespace relay {

// The enclosing state identifies the affected connection, chat or submission.
// No wire payload or translated string participates in a decision.
enum class Issue {
    None, StartupTimeout, Communication, Crashed, Exited, ApprovalLimit, DenialNotSent,
    WriteFailed, ProbeOutput, ProbeFailed, NotFound, NotExecutable, BadVersion, StillRunning,
    MissingHome, InvalidAccount, InitializeTimeout, InitializeRejected, AccountTimeout,
    AccountRejected, UnreadableFolder, StartTimeout, StartRejected, ConflictingSettings,
    Closed, ClosedDuringStart, UnverifiedStart, IncompleteStart, ReusedId,
    ChatUnavailable, AccountChanged, TargetChanged, SendTimeout, SendRejected, InvalidTurn,
    EarlyLimit, TextLimit, ItemLimit, ConflictingFailure, ConflictingInterruption,
    Failed, Interrupted, Declined
};

enum class Diagnostic {
    InvalidJson, Oversized, Truncated, InvalidRpc, InvalidTurn, InvalidThreadSettings,
    UnsubscribeUnused, UnsubscribePrevious, UnknownItem, Stderr
};

// The finite set of categories bounds storage independently of peer traffic.
struct Diagnostics {
    struct Entry {
        Diagnostic code;
        quint64 count;
    };
    QList<Entry> entries;
    quint64 stderrBytes = 0;
    quint64 record(Diagnostic code, quint64 bytes = 0);
};

struct ConnectionInstance {
    quint64 id = 0;
    quint64 generation = 0;
    bool operator==(const ConnectionInstance &) const = default;
};

struct Chat {
    QString id;
    QString cwd;
    QString modelProvider;
    std::optional<QString> modelName;
    quint64 localId = 0;

    bool operator==(const Chat &) const = default;
};

enum class TurnPhase { Idle, Sending, Running, Unconfirmed };
enum class Account { Checking, SignedOut, NotRequired, ChatGPT, ApiKey, Bedrock, Google, Unknown };
enum class ComposerState {
    Offline, Connecting, Sending, Running, Starting, CheckingAccount, SignIn, ChooseProject,
    NewChatRequired, Ready
};

struct Actions {
    ComposerState composer;
    bool canOpenProject;
    bool canSend() const { return composer == ComposerState::Ready; }
};

struct SessionState {
    enum class Phase { Idle, Probing, Starting, Initializing, Ready, Stopping };
    enum class ThreadStatus { Normal, ReusedId, ConflictingSettings };

    ConnectionInstance connection;
    Phase phase = Phase::Idle;
    QString executable;
    QString version;
    QString home;
    Account account = Account::Checking;
    quint64 accountRevision = 0;
    bool accountReady = false;
    Issue error = Issue::None;
    int exitCode = 0;
    Diagnostics diagnostics;
    bool configWarning = false;
    Chat thread;
    ThreadStatus threadStatus = ThreadStatus::Normal;
    quint64 completedStart = 0;
    Issue threadError = Issue::None;

    Actions actions(bool starting, TurnPhase turn) const;
};

struct Connect {
    ConnectionInstance connection;
    QString executable;
};

struct OpenProject {
    ConnectionInstance connection;
    quint64 request;
    QString path;
};

struct SendMessage {
    ConnectionInstance connection;
    quint64 request;
    Chat target;
    quint64 accountRevision;
    QString text;
};

struct Shutdown {};
using Command = std::variant<Connect, OpenProject, SendMessage, Shutdown>;

// Even a string made entirely of six-byte JSON escapes fits the 1 MiB write queue.
inline constexpr int MaxMessageLength = 128 * 1024;
Issue checkSubmission(const SessionState &state, const SendMessage &message,
                      bool starting, TurnPhase turn);

} // namespace relay
