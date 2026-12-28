use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex as AsyncMutex, Notify, oneshot, watch};

use crate::core::directories::ActiveHome;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::logging::RollingFileLog;

use super::acknowledgement::valid_start_result;
use super::process::{CodexLaunch, StderrBuffer};
use super::protocol::{self, RpcError, RpcId};

pub const EVENT_CHANNEL_CAPACITY: usize = 4096;
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub enum TransportEvent {
    Lagged {
        dropped: usize,
    },
    Notification {
        method: String,
        params: Value,
    },
    ServerRequest {
        id: RpcId,
        method: String,
        params: Value,
    },
    Exited {
        exit_code: Option<i32>,
        success: bool,
        stderr_tail: String,
    },
    Malformed {
        line: String,
        error: String,
    },
}

// A transport has one runtime reader. Keep wire order for requests, resolutions,
// turn transitions and exit. Limit the backlog of streaming updates and noise.
// The stdout task must never await space here: the reader can be waiting for an
// RPC reply further down that same pipe.
#[derive(Default)]
pub(crate) struct TransportEvents {
    queue: Mutex<VecDeque<TransportEvent>>,
    ready: Notify,
}

impl TransportEvents {
    fn send(&self, event: TransportEvent) {
        let mut queue = self.queue.lock();
        let recoverable = match &event {
            TransportEvent::Notification { method, .. } => {
                super::mapping::history_update(method).is_some()
            }
            TransportEvent::Malformed { .. } => true,
            _ => false,
        };
        if recoverable && queue.len() >= EVENT_CHANNEL_CAPACITY {
            if let Some(TransportEvent::Lagged { dropped }) = queue.back_mut() {
                *dropped += 1;
                return;
            }
            queue.push_back(TransportEvent::Lagged { dropped: 1 });
        } else {
            queue.push_back(event);
        }
        drop(queue);
        self.ready.notify_one();
    }

    pub(crate) async fn recv(&self) -> TransportEvent {
        loop {
            if let Some(event) = self.queue.lock().pop_front() {
                return event;
            }
            self.ready.notified().await;
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransportConfig {
    pub launch: CodexLaunch,
    pub stderr_log: Option<PathBuf>,
}

struct PendingRequest {
    method: String,
    responder: oneshot::Sender<Reply>,
}

enum Reply {
    Result(Value),
    Error(RpcError),
    Invalid,
}

impl Reply {
    fn into_result(self, method: &str) -> Result<Value, RequestFailure> {
        match self {
            Self::Result(value) => Ok(value),
            Self::Error(error) => Err(rpc_failure(method, error)),
            Self::Invalid => Err(RequestFailure::Uncertain(CoreError::new(
                codes::CODEX_PROTOCOL_ERROR,
                "Codex returned an invalid response",
            ))),
        }
    }
}

/// Only a definite rejection permits retrying a non-idempotent request.
pub(crate) enum RequestFailure {
    Rejected(CoreError),
    Uncertain(CoreError),
}

impl From<RequestFailure> for CoreError {
    fn from(failure: RequestFailure) -> Self {
        match failure {
            RequestFailure::Rejected(error) | RequestFailure::Uncertain(error) => error,
        }
    }
}

pub struct Transport {
    codex_home: Option<ActiveHome>,
    server_alias: OnceLock<String>,
    inner: Arc<TransportInner>,
}

impl Drop for Transport {
    fn drop(&mut self) {
        // All tasks own `Arc<TransportInner>`, so dropping the handle alone would leave the
        // child process running. Signal shutdown as a final safety net for cancelled opens and
        // error paths; explicit `close().await` still waits for the process to exit.
        if !self.inner.closed.load(Ordering::SeqCst) {
            let _ = self.inner.shutdown_tx.send(true);
        }
    }
}

struct TransportInner {
    stdin: AsyncMutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<RpcId, PendingRequest>>,
    next_id: AtomicU64,
    events: Arc<TransportEvents>,
    closed: AtomicBool,
    closed_notify: Notify,
    shutdown_tx: watch::Sender<bool>,
    stderr: Mutex<StderrBuffer>,
    log: Option<RollingFileLog>,
}

impl Transport {
    pub async fn spawn(config: TransportConfig) -> CoreResult<Self> {
        let mut command = config.launch.command(Stdio::piped())?;
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                CoreError::new(
                    codes::CODEX_MISSING,
                    "The codex executable could not be found",
                )
                .with_detail(error.to_string())
            } else {
                CoreError::new(
                    codes::CODEX_UNAVAILABLE,
                    "Could not start the codex app-server process",
                )
                .with_detail(error.to_string())
            }
        })?;

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let log = config.stderr_log.map(RollingFileLog::new);

        let inner = Arc::new(TransportInner {
            stdin: AsyncMutex::new(stdin),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            events: Arc::default(),
            closed: AtomicBool::new(false),
            closed_notify: Notify::new(),
            shutdown_tx,
            stderr: Mutex::new(StderrBuffer::default()),
            log,
        });

        let stdout_task = stdout.map(|stdout| {
            let inner_stdout = Arc::clone(&inner);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                loop {
                    match lines.next_line().await {
                        Ok(Some(line)) => {
                            inner_stdout.handle_line(line);
                        }
                        Ok(None) => break,
                        Err(error) => {
                            tracing_log(format!("codex stdout read failed: {error}"));
                            break;
                        }
                    }
                }
            })
        });

        if let Some(stderr) = stderr {
            let inner_stderr = Arc::clone(&inner);
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                loop {
                    match lines.next_line().await {
                        Ok(Some(line)) => {
                            let chunk = format!("{line}\n");
                            inner_stderr.stderr.lock().push(&chunk);
                            if let Some(log) = &inner_stderr.log {
                                log.append(&chunk);
                            }
                        }
                        Ok(None) => break,
                        Err(_) => break,
                    }
                }
            });
        }

        let inner_exit = Arc::clone(&inner);
        tokio::spawn(async move {
            let status = tokio::select! {
                result = child.wait() => result.ok(),
                _ = wait_for_shutdown(shutdown_rx) => {
                    let _ = child.start_kill();
                    child.wait().await.ok()
                }
            };
            // A reaped child can still have replies and a final completed turn
            // in its pipe. Drain those before failing RPCs and publishing exit.
            // A descendant may inherit stdout and keep the pipe open indefinitely.
            if let Some(mut reader) = stdout_task
                && tokio::time::timeout(Duration::from_secs(2), &mut reader)
                    .await
                    .is_err()
            {
                reader.abort();
                let _ = reader.await;
                log::warn!("Timed out draining Codex stdout after exit");
            }
            let exit_code = status.and_then(|status| status.code());
            let success = status.map(|status| status.success()).unwrap_or(false);
            inner_exit.mark_closed(exit_code, success);
        });

        Ok(Self {
            inner,
            codex_home: config.launch.codex_home,
            server_alias: OnceLock::new(),
        })
    }

    pub(crate) fn events(&self) -> Arc<TransportEvents> {
        self.inner.events.clone()
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    pub fn stderr_tail(&self) -> String {
        self.inner.stderr.lock().tail()
    }

    pub async fn initialize(&self) -> CoreResult<Value> {
        let params = serde_json::to_value(protocol::initialize_params())?;
        let result = self
            .request_value("initialize", params, Some(INITIALIZE_TIMEOUT))
            .await?;
        if let Some(home) = &self.codex_home {
            let reported = result["codexHome"].as_str();
            home.check_server(reported)?;
            // A wrapper can supply a symlink that initially resolves to our
            // home. Keep checking that name as well for the server's lifetime.
            if let Some(alias) = reported.filter(|path| *path != home.info.path) {
                let _ = self.server_alias.set(alias.to_owned());
            }
        }
        self.notify("initialized", json!({})).await?;
        Ok(result)
    }

    pub async fn notify(&self, method: &str, params: Value) -> CoreResult<()> {
        let message = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        self.write_message(&message).await.map_err(Into::into)
    }

    pub async fn request<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> CoreResult<T> {
        let value = self.request_value(method, params, timeout).await?;
        Self::decode(method, value)
    }

    // Only this exact Codex 0.179.0 reply proves that this ID has no rollout.
    // Do not use the broader "missing session" classification for replacement.
    pub(crate) async fn resume_thread(
        &self,
        params: protocol::ThreadResumeParams,
        timeout: Duration,
    ) -> CoreResult<Option<protocol::ThreadResumeResponse>> {
        const METHOD: &str = "thread/resume";
        let reply = self
            .exchange(METHOD, serde_json::to_value(&params)?, Some(timeout))
            .await?;
        if let Reply::Error(error) = &reply
            && error.code == -32600
            && error.message == format!("no rollout found for thread id {}", params.thread_id)
        {
            return Ok(None);
        }
        Self::decode(METHOD, reply.into_result(METHOD)?).map(Some)
    }

    fn decode<T: DeserializeOwned>(method: &str, value: Value) -> CoreResult<T> {
        serde_json::from_value(value).map_err(|error| {
            CoreError::new(
                codes::CODEX_PROTOCOL_ERROR,
                format!("Invalid response payload for {method}"),
            )
            .with_detail(error.to_string())
        })
    }

    pub async fn request_value(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> CoreResult<Value> {
        Ok(self.request_with_outcome(method, params, timeout).await?)
    }

    pub(crate) async fn request_with_outcome(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value, RequestFailure> {
        self.exchange(method, params, timeout)
            .await?
            .into_result(method)
    }

    async fn exchange(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Reply, RequestFailure> {
        use RequestFailure::{Rejected, Uncertain};
        if self.is_closed() {
            return Err(Rejected(CoreError::new(
                codes::CODEX_PROCESS_EXITED,
                "Codex app-server is no longer running",
            )));
        }
        let id = RpcId::Number(self.inner.next_id.fetch_add(1, Ordering::SeqCst));
        let (responder, response_rx) = oneshot::channel();
        self.inner.pending.lock().insert(
            id.clone(),
            PendingRequest {
                method: method.to_string(),
                responder,
            },
        );

        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        if let Err(error) = self.write_message(&message).await {
            self.inner.pending.lock().remove(&id);
            return Err(error);
        }

        let wait = timeout.unwrap_or(DEFAULT_REQUEST_TIMEOUT);
        match tokio::time::timeout(wait, response_rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => Err(Uncertain(CoreError::new(
                codes::CODEX_PROCESS_EXITED,
                "Codex app-server exited before responding",
            ))),
            Err(_) => {
                self.inner.pending.lock().remove(&id);
                Err(Uncertain(CoreError::new(
                    codes::CODEX_UNAVAILABLE,
                    format!("Timed out waiting for Codex response to {method}"),
                )))
            }
        }
    }

    pub async fn respond(&self, id: &RpcId, result: Value) -> CoreResult<()> {
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        });
        self.write_message(&message).await.map_err(Into::into)
    }

    pub async fn respond_error(&self, id: &RpcId, code: i64, message: &str) -> CoreResult<()> {
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        });
        self.write_message(&message).await.map_err(Into::into)
    }

    pub async fn close(&self) {
        // Closing stdin gives app-server a chance to observe EOF cleanly. If it does not
        // exit promptly, the shutdown channel makes the exit task terminate it.
        *self.inner.stdin.lock().await = None;
        if self.is_closed() {
            return;
        }
        let graceful = self.inner.closed_notify.notified();
        if self.is_closed() {
            return;
        }
        if tokio::time::timeout(Duration::from_millis(150), graceful)
            .await
            .is_ok()
        {
            return;
        }
        let _ = self.inner.shutdown_tx.send(true);
        if !self.is_closed() {
            let notified = self.inner.closed_notify.notified();
            if !self.is_closed() {
                let _ = tokio::time::timeout(Duration::from_secs(2), notified).await;
            }
        }
    }

    async fn write_message(&self, message: &Value) -> Result<(), RequestFailure> {
        use RequestFailure::{Rejected, Uncertain};
        let mut serialized = serde_json::to_string(message).map_err(|e| Rejected(e.into()))?;
        serialized.push('\n');
        let mut guard = self.inner.stdin.lock().await;
        let Some(stdin) = guard.as_mut() else {
            return Err(Rejected(CoreError::new(
                codes::CODEX_PROCESS_EXITED,
                "Codex app-server stdin is closed",
            )));
        };
        // Check after waiting for other writers, while we can still guarantee
        // that none of this message has been delivered.
        if let Some(home) = &self.codex_home {
            match self.server_alias.get() {
                Some(alias) => home.check_server(Some(alias)),
                None => home.check(),
            }
            .map_err(Rejected)?;
        }
        let io_failure = |message: &str, error: std::io::Error| {
            Uncertain(
                CoreError::new(codes::CODEX_PROCESS_EXITED, message).with_detail(error.to_string()),
            )
        };
        stdin
            .write_all(serialized.as_bytes())
            .await
            .map_err(|e| io_failure("Could not write to Codex app-server", e))?;
        stdin
            .flush()
            .await
            .map_err(|e| io_failure("Could not flush Codex app-server input", e))
    }
}

impl TransportInner {
    fn handle_line(self: &Arc<Self>, line: String) {
        if line.trim().is_empty() {
            return;
        }
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                self.events.send(TransportEvent::Malformed {
                    line: truncate(&line, 512),
                    error: error.to_string(),
                });
                return;
            }
        };

        let id = value
            .get("id")
            .filter(|value| !value.is_null())
            .and_then(|value| serde_json::from_value::<RpcId>(value.clone()).ok());
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let params = value.get("params").cloned().unwrap_or(Value::Null);

        match (id, method) {
            (Some(id), Some(method)) => {
                self.events
                    .send(TransportEvent::ServerRequest { id, method, params });
            }
            (Some(id), None) => {
                let Some(pending) = self.pending.lock().remove(&id) else {
                    tracing_log(format!("ignoring response for unknown request id {id}"));
                    return;
                };
                // A malformed or conflicting envelope is not proof that a
                // non-idempotent operation was rejected.
                let result = match (value.get("result"), value.get("error")) {
                    (Some(result), None) if valid_start_result(&pending.method, result) => {
                        Reply::Result(result.clone())
                    }
                    (None, Some(error))
                        if error.is_object()
                            && let Ok(error) =
                                serde_json::from_value::<RpcError>(error.clone()) =>
                    {
                        Reply::Error(error)
                    }
                    _ => Reply::Invalid,
                };
                let _ = pending.responder.send(result);
            }
            (None, Some(method)) => {
                self.events
                    .send(TransportEvent::Notification { method, params });
            }
            (None, None) => {
                self.events.send(TransportEvent::Malformed {
                    line: truncate(&line, 512),
                    error: "JSON-RPC message has neither id nor method".into(),
                });
            }
        }
    }

    fn mark_closed(self: &Arc<Self>, exit_code: Option<i32>, success: bool) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let tail = self.stderr.lock().tail();
        let pending = std::mem::take(&mut *self.pending.lock());
        let error = RpcError {
            code: -32001,
            message: "Codex app-server exited".into(),
            data: Some(json!({ "exitCode": exit_code, "stderrTail": tail })),
        };
        for (_, pending) in pending {
            let _ = pending.responder.send(Reply::Error(RpcError {
                code: error.code,
                message: format!("Codex app-server exited during {}", pending.method),
                data: error.data.clone(),
            }));
        }
        self.events.send(TransportEvent::Exited {
            exit_code,
            success,
            stderr_tail: tail,
        });
        self.closed_notify.notify_waiters();
    }
}

async fn wait_for_shutdown(mut rx: watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    loop {
        if rx.changed().await.is_err() || *rx.borrow() {
            return;
        }
    }
}

fn truncate(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

fn tracing_log(message: String) {
    // stdout is reserved for JSONL, so transport diagnostics go through the
    // bounded file logger configured by the shell.
    log::warn!("{message}");
}

fn rpc_failure(method: &str, error: RpcError) -> RequestFailure {
    // A fork can be saved before the server encounters an internal error.
    // Only JSON-RPC parsing, method and parameter rejections prove that
    // dispatch failed. An application error (even "not found") proves less.
    let fork_may_exist = method == "thread/fork" && !matches!(error.code, -32700 | -32602..=-32600);
    let error = classify_rpc_error(method, error);
    if fork_may_exist || error.code == codes::CODEX_PROCESS_EXITED {
        RequestFailure::Uncertain(error)
    } else {
        RequestFailure::Rejected(error)
    }
}

fn classify_rpc_error(method: &str, error: RpcError) -> CoreError {
    let lower = error.message.to_ascii_lowercase();
    let code = if error.code == -32001 || lower.contains("app-server exited") {
        codes::CODEX_PROCESS_EXITED
    } else if lower.contains("not logged in")
        || lower.contains("login required")
        || lower.contains("authentication required")
    {
        codes::CODEX_NOT_LOGGED_IN
    } else if operation_targets_existing_thread(method)
        && (error.code == -32004 || is_missing_thread_error_message(&lower))
    {
        codes::SESSION_MISSING
    } else {
        codes::CODEX_PROTOCOL_ERROR
    };
    CoreError::new(code, format!("Codex rejected {method}: {}", error.message))
        .with_detail(format!("code={} data={:?}", error.code, error.data))
}

fn operation_targets_existing_thread(method: &str) -> bool {
    matches!(
        method,
        "thread/resume"
            | "thread/read"
            | "thread/archive"
            | "thread/unarchive"
            | "thread/delete"
            | "thread/name/set"
            | "thread/fork"
            | "thread/goal/get"
            | "thread/goal/set"
            | "thread/goal/clear"
            | "thread/compact/start"
            | "turn/start"
            | "turn/steer"
            | "turn/interrupt"
    )
}

pub(crate) fn is_missing_thread_error_message(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("thread not found")
        || lower.contains("thread was not found")
        || lower.contains("thread does not exist")
        || lower.contains("thread doesn't exist")
        || lower.contains("thread has been deleted")
        || lower.contains("no such thread")
        || lower.contains("unknown thread")
        || lower.contains("no rollout found")
        || lower.contains("no archived rollout found")
        || (lower.starts_with("thread ")
            && (lower.contains("not found")
                || lower.contains("does not exist")
                || lower.contains("doesn't exist")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pre_dispatch_fork_errors_allow_retry() {
        let failure = |code| {
            rpc_failure(
                "thread/fork",
                RpcError {
                    code,
                    message: "thread not found".into(),
                    data: None,
                },
            )
        };
        for code in [-32700, -32600, -32601, -32602] {
            assert!(matches!(failure(code), RequestFailure::Rejected(_)));
        }
        for code in [-32603, -32004, -32001, -32000, 1] {
            assert!(matches!(failure(code), RequestFailure::Uncertain(_)));
        }
    }

    #[test]
    fn classifies_rpc_errors_into_domain_codes() {
        let missing = classify_rpc_error(
            "thread/delete",
            RpcError {
                code: -32004,
                message: "thread not found".to_string(),
                data: None,
            },
        );
        assert_eq!(missing.code, codes::SESSION_MISSING);

        let exited = classify_rpc_error(
            "turn/start",
            RpcError {
                code: -32001,
                message: "Codex app-server exited".to_string(),
                data: None,
            },
        );
        assert_eq!(exited.code, codes::CODEX_PROCESS_EXITED);

        let unauthenticated = classify_rpc_error(
            "turn/start",
            RpcError {
                code: -32600,
                message: "Login required".to_string(),
                data: None,
            },
        );
        assert_eq!(unauthenticated.code, codes::CODEX_NOT_LOGGED_IN);

        let protocol = classify_rpc_error(
            "turn/start",
            RpcError {
                code: -32602,
                message: "invalid input".to_string(),
                data: None,
            },
        );
        assert_eq!(protocol.code, codes::CODEX_PROTOCOL_ERROR);

        let missing_cwd = classify_rpc_error(
            "thread/start",
            RpcError {
                code: -32602,
                message: "cwd not found".to_string(),
                data: None,
            },
        );
        assert_eq!(missing_cwd.code, codes::CODEX_PROTOCOL_ERROR);

        let missing_model = classify_rpc_error(
            "thread/resume",
            RpcError {
                code: -32602,
                message: "model not found".to_string(),
                data: None,
            },
        );
        assert_eq!(missing_model.code, codes::CODEX_PROTOCOL_ERROR);

        let named_missing = classify_rpc_error(
            "thread/read",
            RpcError {
                code: -32600,
                message: "Thread thread-123 was not found".to_string(),
                data: None,
            },
        );
        assert_eq!(named_missing.code, codes::SESSION_MISSING);

        let missing_rollout = classify_rpc_error(
            "thread/resume",
            RpcError {
                code: -32600,
                message: "no rollout found for thread id thread-123".to_string(),
                data: None,
            },
        );
        assert_eq!(missing_rollout.code, codes::SESSION_MISSING);

        let not_loaded = classify_rpc_error(
            "thread/read",
            RpcError {
                code: -32600,
                message: "thread not loaded: thread-123".to_string(),
                data: None,
            },
        );
        assert_eq!(not_loaded.code, codes::CODEX_PROTOCOL_ERROR);
    }
}
