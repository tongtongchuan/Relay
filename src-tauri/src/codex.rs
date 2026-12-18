mod history;
mod session;
use crate::{Outcome, profile::Target};
pub use history::{HistoryPage, ThreadPage, TurnSummary};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use session::Command as SessionCommand;
pub use session::{Event, Failure};
use std::{io, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::Command,
    sync::{Mutex, mpsc, oneshot},
    task::JoinHandle,
    time::timeout,
};

const INITIALIZE_ID: u64 = 1;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_GRACE: Duration = Duration::from_millis(1500);

#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Generating,
    Approval,
}

impl Activity {
    fn from_status(status: &Value) -> Option<Self> {
        if status["type"] != "active" {
            return None;
        }
        let waiting = status["activeFlags"]
            .as_array()
            .is_some_and(|flags| flags.iter().any(|flag| flag == "waitingOnApproval"));
        Some(if waiting {
            Self::Approval
        } else {
            Self::Generating
        })
    }
}

// An in-progress or unrecognized status has no confirmed terminal outcome.
fn turn_outcome(status: &str) -> Option<Outcome> {
    match status {
        "completed" => Some(Outcome::Completed),
        "interrupted" => Some(Outcome::Stopped),
        "failed" => Some(Outcome::Failed),
        _ => None,
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ConnectionError {
    Missing,
    CodexStorage,
    Launch,
    HandshakeTimeout,
    Protocol,
    Disconnected,
}

/// Equality and serialization use the same normalized display name.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String")]
pub struct Platform(String);

impl TryFrom<String> for Platform {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let name = value.trim();
        let display = match name.to_ascii_lowercase().as_str() {
            "" => return Err("Empty Codex platform name"),
            "linux" => "Linux",
            "windows" => "Windows",
            "macos" => "macOS",
            _ => name,
        };
        Ok(Self(display.to_owned()))
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Unsupported,
    Ready { version: String, platform: Platform },
    Failed { reason: ConnectionError },
}

pub struct LaunchPaths {
    pub package: PathBuf,
    pub home: PathBuf,
    pub executable: PathBuf,
}

#[derive(Default)]
pub struct Codex(Mutex<Option<ProcessHandle>>);

struct ProcessHandle {
    queue: mpsc::Sender<SessionCommand>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl ProcessHandle {
    async fn shutdown(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

impl Codex {
    /// Replaces the previous process. Only `report` signals readiness or failure.
    /// Each attempt emits at most one Ready, then at most one terminal Failed.
    /// Explicit shutdown and replacement end the stream silently.
    pub async fn connect(
        &self,
        paths: LaunchPaths,
        report: impl Fn(Status) + Send + Sync + 'static,
    ) {
        let mut active = self.0.lock().await;
        if let Some(previous) = active.take() {
            previous.shutdown().await;
        }

        let (stop, stopped) = oneshot::channel();
        let (queue, incoming) = mpsc::channel(32);
        let task = tokio::spawn(async move {
            if let Err(reason) = run(paths, stopped, incoming, &report).await {
                report(Status::Failed { reason });
            }
        });
        *active = Some(ProcessHandle { queue, stop, task });
    }

    /// A turn has its own ordered stream. CheckHistory ends a stream whose
    /// interrupt was accepted but whose final outcome is still unknown.
    pub(crate) async fn send(
        &self,
        target: Target,
        attempt: u64,
        thread: Option<String>,
        text: String,
        images: Vec<String>,
        report: impl Fn(Event) + Send + 'static,
    ) {
        let request = session::Submission::new(target, attempt, thread, text, images, report);
        // Dropping a submission also terminates its stream when the queue has closed.
        let _ = self.enqueue(SessionCommand::Send(Box::new(request))).await;
    }

    pub async fn stop(&self, attempt: u64) -> Result<(), Failure> {
        self.enqueue(SessionCommand::Stop(attempt)).await
    }

    pub async fn decide(
        &self,
        attempt: u64,
        token: uuid::Uuid,
        allow: bool,
    ) -> Result<(), Failure> {
        let (reply, result) = oneshot::channel();
        self.enqueue(SessionCommand::Decide {
            attempt,
            token,
            allow,
            reply,
        })
        .await?;
        result.await.map_err(|_| Failure::Offline)?
    }

    async fn enqueue(&self, command: SessionCommand) -> Result<(), Failure> {
        let queue = self
            .0
            .lock()
            .await
            .as_ref()
            .ok_or(Failure::Offline)?
            .queue
            .clone();
        queue.send(command).await.map_err(|_| Failure::Offline)
    }

    pub async fn shutdown(&self) {
        if let Some(active) = self.0.lock().await.take() {
            active.shutdown().await;
        }
    }
}

async fn run(
    LaunchPaths {
        package,
        home,
        executable,
    }: LaunchPaths,
    stopped: oneshot::Receiver<()>,
    incoming: mpsc::Receiver<SessionCommand>,
    report: &impl Fn(Status),
) -> Result<(), ConnectionError> {
    let program = package
        .join("bin")
        .join(format!("codex-app-server{}", std::env::consts::EXE_SUFFIX));
    if !program.is_file() {
        return Err(ConnectionError::Missing);
    }
    std::fs::create_dir_all(&home).map_err(|_| ConnectionError::CodexStorage)?;
    let mut command = Command::new(program);
    command
        .args(["--listen", "stdio://"])
        .env("CODEX_HOME", &home)
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW

    let mut child = command.spawn().map_err(|_| ConnectionError::Launch)?;
    let mut input = child.stdin.take().ok_or(ConnectionError::Launch)?;
    let output = child.stdout.take().ok_or(ConnectionError::Launch)?;
    let mut output = BufReader::new(output);
    let result = tokio::select! {
        biased;
        _ = stopped => Ok(()),
        result = async {
            let ready = timeout(HANDSHAKE_TIMEOUT, handshake(&mut input, &mut output))
                .await.map_err(|_| ConnectionError::HandshakeTimeout)??;
            report(ready);
            session::serve(&mut input, &mut output, incoming, &executable, || report(Status::Unsupported)).await
        } => result,
    };
    drop(input);
    if timeout(EXIT_GRACE, child.wait()).await.is_err() {
        let _ = child.kill().await;
    }
    result
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeResponse {
    user_agent: String,
    codex_home: PathBuf,
    platform_os: Platform,
}

async fn handshake(
    input: &mut (impl AsyncWrite + Unpin),
    output: &mut BufReader<impl AsyncRead + Unpin>,
) -> Result<Status, ConnectionError> {
    let request = json!({
        "id": INITIALIZE_ID,
        "method": "initialize",
        "params": { "clientInfo": {
            "name": "relay", "title": "Relay", "version": env!("CARGO_PKG_VERSION")
        }}
    });
    input.write_all(format!("{request}\n").as_bytes()).await?;
    let mut line = Vec::new();
    loop {
        line.clear();
        // Only initialization is expected here. Bound the bytes accepted before LF.
        let count = (&mut *output)
            .take(1024 * 1024)
            .read_until(b'\n', &mut line)
            .await?;
        if count == 0 {
            return Err(ConnectionError::Disconnected);
        }
        if line.last() != Some(&b'\n') {
            return Err(ConnectionError::Protocol);
        }
        let mut message: Value =
            serde_json::from_slice(&line).map_err(|_| ConnectionError::Protocol)?;
        if message.get("method").is_some() || message["id"] != INITIALIZE_ID {
            continue;
        }
        let result: InitializeResponse = serde_json::from_value(message["result"].take())
            .map_err(|_| ConnectionError::Protocol)?;
        if !result.codex_home.is_absolute() {
            return Err(ConnectionError::Protocol);
        }
        // Only expose the version. The rest of userAgent may contain host information.
        let version = result
            .user_agent
            .split_whitespace()
            .next()
            .and_then(|part| part.split_once('/'))
            .map(|(_, version)| version.to_owned())
            .unwrap_or_default();
        input.write_all(b"{\"method\":\"initialized\"}\n").await?;
        return Ok(Status::Ready {
            version,
            platform: result.platform_os,
        });
    }
}

impl From<io::Error> for ConnectionError {
    fn from(_: io::Error) -> Self {
        Self::Disconnected
    }
}

#[cfg(test)]
mod tests;
