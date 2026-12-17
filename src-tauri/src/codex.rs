use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::Command,
    sync::{Mutex, oneshot},
    task::JoinHandle,
    time::timeout,
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_GRACE: Duration = Duration::from_millis(1500);

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Missing,
    Storage,
    Launch,
    Timeout,
    Protocol,
    Disconnected,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Ready { version: String, platform: String },
    Failed { reason: Problem },
}

#[derive(Default)]
pub struct Codex(Mutex<Option<Connection>>);

struct Connection {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Connection {
    async fn shutdown(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

impl Codex {
    pub async fn connect(
        &self,
        package: &Path,
        home: &Path,
        report: impl Fn(Status) + Send + Sync + 'static,
    ) -> Result<(), Problem> {
        // Serialize replacements so two processes never share the same home during a retry.
        let mut active = self.0.lock().await;
        if let Some(previous) = active.take() {
            previous.shutdown().await;
        }

        let program = package
            .join("bin")
            .join(format!("codex-app-server{}", std::env::consts::EXE_SUFFIX));
        if !program.is_file() {
            return Err(Problem::Missing);
        }
        std::fs::create_dir_all(home).map_err(|_| Problem::Storage)?;
        let mut command = Command::new(program);
        command
            .args(["--listen", "stdio://"])
            .env("CODEX_HOME", home)
            .current_dir(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW

        let mut child = command.spawn().map_err(|_| Problem::Launch)?;
        let mut input = child.stdin.take().ok_or(Problem::Launch)?;
        let output = child.stdout.take().ok_or(Problem::Launch)?;
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            let mut output = BufReader::new(output);
            let result = tokio::select! {
                _ = stopped => Ok(()),
                result = async {
                    let ready = timeout(HANDSHAKE_TIMEOUT, handshake(&mut input, &mut output))
                        .await.map_err(|_| Problem::Timeout)??;
                    report(ready);
                    // Keep draining notifications even while no conversations are open.
                    let _ = tokio::io::copy(&mut output, &mut tokio::io::sink()).await;
                    Err(Problem::Disconnected)
                } => result,
            };
            drop(input);
            if timeout(EXIT_GRACE, child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
            if let Err(reason) = result {
                report(Status::Failed { reason });
            }
        });
        *active = Some(Connection { stop, task });
        Ok(())
    }

    pub async fn shutdown(&self) {
        if let Some(active) = self.0.lock().await.take() {
            active.shutdown().await;
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitializeResponse {
    user_agent: String,
    codex_home: PathBuf,
    platform_os: String,
}

async fn handshake(
    input: &mut (impl AsyncWrite + Unpin),
    output: &mut BufReader<impl AsyncRead + Unpin>,
) -> Result<Status, Problem> {
    let request = json!({
        "id": 1,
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
            return Err(Problem::Disconnected);
        }
        if line.last() != Some(&b'\n') {
            return Err(Problem::Protocol);
        }
        let mut message: Value = serde_json::from_slice(&line).map_err(|_| Problem::Protocol)?;
        if message.get("method").is_some() || message["id"] != 1 {
            continue;
        }
        let result: InitializeResponse =
            serde_json::from_value(message["result"].take()).map_err(|_| Problem::Protocol)?;
        if !result.codex_home.is_absolute() || result.platform_os.is_empty() {
            return Err(Problem::Protocol);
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

impl From<io::Error> for Problem {
    fn from(_: io::Error) -> Self {
        Self::Disconnected
    }
}

#[cfg(test)]
mod tests;
