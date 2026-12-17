//! One owner for the stdio stream, including request correlation and turn routing.
use super::ConnectionError;
use crate::profile::Target;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::mpsc,
    time::{Instant, interval},
};

#[derive(Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Started { thread_id: String },
    Delta { item_id: String, delta: String },
    Message { item_id: String, text: String },
    Completed,
    Failed { reason: Failure },
}

#[derive(Debug, Serialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    Offline,
    Busy,
    InvalidMessage,
    WrongTarget,
    ThreadUnavailable,
    RequestFailed,
    ApprovalRequired,
    NoReply,
    Timeout,
    #[serde(untagged)]
    #[cfg_attr(test, schemars(skip))]
    Profile(crate::profile::Problem),
}

pub(super) struct Submission {
    target: Target,
    thread: Option<String>,
    text: String,
    stream: Stream,
}

impl Submission {
    pub fn new(
        target: Target,
        thread: Option<String>,
        text: String,
        report: impl Fn(Event) + Send + 'static,
    ) -> Self {
        Self {
            target,
            thread,
            text,
            stream: Stream(Some(Box::new(report))),
        }
    }
}

struct Stream(Option<Box<dyn Fn(Event) + Send>>);

impl Stream {
    fn send(&self, event: Event) {
        if let Some(report) = &self.0 {
            report(event);
        }
    }

    fn finish(mut self, result: Result<(), Failure>) {
        if let Some(report) = self.0.take() {
            report(match result {
                Ok(()) => Event::Completed,
                Err(reason) => Event::Failed { reason },
            });
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.send(Event::Failed {
            reason: Failure::Offline,
        });
    }
}

#[derive(PartialEq)]
struct Route {
    cwd: PathBuf,
    provider: String,
    model: String,
}

impl Route {
    fn validate(&self, result: &Value, previous: Option<&str>) -> Result<String, Failure> {
        let thread = &result["thread"];
        let id = thread["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or(Failure::WrongTarget)?;
        let matches_folder = |value: &Value| {
            value
                .as_str()
                .and_then(|s| dunce::canonicalize(s).ok())
                .as_ref()
                == Some(&self.cwd)
        };
        if previous.is_some_and(|old| old != id)
            || !matches_folder(&result["cwd"])
            || !matches_folder(&thread["cwd"])
            || result["modelProvider"] != self.provider
            || thread["modelProvider"] != self.provider
            || result["model"] != self.model
            || thread["model"] != self.model
        {
            return Err(Failure::WrongTarget);
        }
        Ok(id.to_owned())
    }
}

struct Opening {
    route: Route,
    previous: Option<String>,
    text: String,
    stream: Stream,
    since: Instant,
}

struct Turn {
    stream: Stream,
    request: u64,
    since: Instant,
    id: Option<String>,
    early: Vec<Value>,
    replied: bool,
    declined: bool,
}

#[derive(Default)]
struct Session {
    sequence: u64,
    routes: HashMap<String, Route>,
    opening: HashMap<u64, Opening>,
    turns: HashMap<String, Turn>,
}

impl Session {
    fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence + 1 // initialize used id 1
    }

    fn submit(&mut self, request: Submission, executable: &Path) -> Option<Value> {
        let Submission {
            target,
            thread,
            text,
            stream,
        } = request;
        if text.trim().is_empty() || text.len() > 1024 * 1024 {
            stream.finish(Err(Failure::InvalidMessage));
            return None;
        }
        let route = Route {
            cwd: target.cwd,
            provider: target.provider.codex_id(),
            model: target.model,
        };
        let (method, params) = if let Some(previous) = &thread {
            let Some(bound) = self.routes.get(previous) else {
                stream.finish(Err(Failure::ThreadUnavailable));
                return None;
            };
            if bound != &route {
                stream.finish(Err(Failure::WrongTarget));
                return None;
            }
            if self.turns.contains_key(previous)
                || self.opening.values().any(|open| open.previous == thread)
            {
                stream.finish(Err(Failure::Busy));
                return None;
            }
            // Ask for the live settings without overriding a mismatched route.
            (
                "thread/resume",
                json!({"threadId": previous, "excludeTurns": true}),
            )
        } else {
            let provider = json!({
                "name": target.provider.name, "base_url": target.provider.base_url,
                "wire_api": "responses",
                "auth": {
                    "command": executable, "cwd": target.auth_dir,
                    "args": ["--relay-provider-token", target.provider.id],
                    "refresh_interval_ms": 1
                }
            });
            (
                "thread/start",
                json!({
                    "cwd": route.cwd, "modelProvider": route.provider, "model": route.model,
                    "config": { "model_providers": { (route.provider.clone()): provider } }
                }),
            )
        };
        let id = self.next();
        self.opening.insert(
            id,
            Opening {
                route,
                previous: thread,
                text,
                stream,
                since: Instant::now(),
            },
        );
        Some(json!({"id": id, "method": method, "params": params}))
    }

    fn opened(&mut self, open: Opening, result: &Value) -> Option<Value> {
        let Opening {
            route,
            previous,
            text,
            stream,
            ..
        } = open;
        let thread = match route.validate(result, previous.as_deref()) {
            Ok(id) if previous.is_some() || !self.routes.contains_key(&id) => id,
            _ => {
                stream.finish(Err(Failure::WrongTarget));
                return None;
            }
        };
        self.routes.insert(thread.clone(), route);
        let request = self.next();
        stream.send(Event::Started {
            thread_id: thread.clone(),
        });
        self.turns.insert(
            thread.clone(),
            Turn {
                stream,
                request,
                since: Instant::now(),
                id: None,
                early: Vec::new(),
                replied: false,
                declined: false,
            },
        );
        Some(json!({"method":"turn/start", "id": request, "params":{
            "threadId":thread, "input":[{"type":"text","text":text}]
        }}))
    }

    fn receive(&mut self, message: Value) -> Option<Value> {
        let params = &message["params"];
        if let Some(method) = message["method"].as_str() {
            if let Some(id) = message.get("id") {
                // Never auto-grant permissions. Keep the server unblocked until
                // the interactive approval UI can handle these requests.
                if let Some(turn) = params["threadId"]
                    .as_str()
                    .and_then(|id| self.turns.get_mut(id))
                {
                    turn.declined = true;
                }
                return Some(match method {
                    "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                        json!({"id":id,"result":{"decision":"decline"}})
                    }
                    "item/permissions/requestApproval" => {
                        json!({"id":id,"result":{"permissions":{},"scope":"turn"}})
                    }
                    _ => json!({"id":id,"error":{"code":-32601,"message":"Unsupported request"}}),
                });
            }
            self.notification(message);
            return None;
        }
        let request = message["id"].as_u64()?;
        if let Some(open) = self.opening.remove(&request) {
            if message.get("error").is_some() {
                open.stream.finish(Err(Failure::RequestFailed));
                return None;
            }
            return self.opened(open, &message["result"]);
        }
        let (thread, turn) = self
            .turns
            .iter_mut()
            .find(|(_, t)| t.request == request && t.id.is_none())?;
        let Some(id) = message["result"]["turn"]["id"].as_str() else {
            let thread = thread.clone();
            self.turns
                .remove(&thread)?
                .stream
                .finish(Err(Failure::RequestFailed));
            return None;
        };
        turn.id = Some(id.to_owned());
        for event in std::mem::take(&mut turn.early) {
            self.notification(event);
        }
        None
    }

    fn notification(&mut self, event: Value) {
        let params = &event["params"];
        let Some(thread) = params["threadId"].as_str() else {
            return;
        };
        let Some(turn) = self.turns.get_mut(thread) else {
            return;
        };
        let Some(turn_id) = turn.id.as_deref() else {
            turn.early.push(event);
            return;
        };
        let method = event["method"].as_str();
        if method == Some("turn/completed") {
            if params["turn"]["id"] != turn_id {
                return;
            }
            let turn = self.turns.remove(thread).unwrap();
            let result = if turn.declined {
                Err(Failure::ApprovalRequired)
            } else if params["turn"]["status"] != "completed" {
                Err(Failure::RequestFailed)
            } else if !turn.replied {
                Err(Failure::NoReply)
            } else {
                Ok(())
            };
            turn.stream.finish(result);
            return;
        }
        if params["turnId"] != turn_id {
            return;
        }
        let item = &params["item"];
        match method {
            Some("item/agentMessage/delta") => {
                if let (Some(id), Some(delta)) =
                    (params["itemId"].as_str(), params["delta"].as_str())
                {
                    turn.replied |= !delta.is_empty();
                    turn.stream.send(Event::Delta {
                        item_id: id.to_owned(),
                        delta: delta.to_owned(),
                    });
                }
            }
            Some("item/completed") if item["type"] == "agentMessage" => {
                if let (Some(id), Some(text)) = (item["id"].as_str(), item["text"].as_str()) {
                    turn.replied |= !text.is_empty();
                    turn.stream.send(Event::Message {
                        item_id: id.to_owned(),
                        text: text.to_owned(),
                    });
                }
            }
            _ => {}
        }
    }

    fn expire(&mut self) {
        let timeout = Duration::from_secs(60);
        for (_, open) in self.opening.extract_if(|_, o| o.since.elapsed() > timeout) {
            open.stream.finish(Err(Failure::Timeout));
        }
        for (_, turn) in self
            .turns
            .extract_if(|_, t| t.id.is_none() && t.since.elapsed() > timeout)
        {
            turn.stream.finish(Err(Failure::Timeout));
        }
    }
}

pub(super) async fn serve(
    input: &mut (impl AsyncWrite + Unpin),
    output: &mut BufReader<impl AsyncRead + Unpin>,
    mut queue: mpsc::Receiver<Submission>,
    executable: &Path,
) -> Result<(), ConnectionError> {
    const LIMIT: usize = 16 * 1024 * 1024;
    let mut state = Session::default();
    let mut line = Vec::new();
    let mut check = interval(Duration::from_secs(1));
    loop {
        // read_until preserves a partially read frame if another branch wins.
        let mut limited = (&mut *output).take((LIMIT - line.len()) as u64);
        let outgoing = tokio::select! {
            request = queue.recv() => match request {
                Some(request) => state.submit(request, executable),
                None => return Ok(()),
            },
            result = limited.read_until(b'\n', &mut line) => {
                if result? == 0 { return Err(ConnectionError::Disconnected); }
                if line.last() != Some(&b'\n') { return Err(ConnectionError::Protocol); }
                let event = serde_json::from_slice(&line).map_err(|_| ConnectionError::Protocol)?;
                line.clear();
                state.receive(event)
            }
            _ = check.tick() => { state.expire(); None }
        };
        if let Some(frame) = outgoing {
            input.write_all(format!("{frame}\n").as_bytes()).await?;
        }
    }
}

#[cfg(test)]
mod tests;
