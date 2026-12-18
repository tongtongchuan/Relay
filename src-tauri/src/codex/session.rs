//! One owner for the stdio stream, including request correlation and turn routing.
use super::{Activity, ConnectionError, INITIALIZE_ID, turn_outcome};
mod approval;
mod route;
use crate::{Outcome, profile::Target};
#[cfg(test)]
pub(super) use approval::PromptKind;
use approval::{Approvals, Policy, Prompt};
use route::{Next, Route};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
    time::{Instant, interval},
};
use uuid::Uuid;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
// Acknowledgement and turn/completed are independent. Allow the notification
// to arrive before falling back to the read-only history path.
const INTERRUPT_COMPLETION_GRACE: Duration = Duration::from_secs(15);
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Started {
        thread_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        policy: Option<Policy>,
    },
    Approval {
        prompt: Prompt,
    },
    Resolved {
        token: Uuid,
    },
    Unsupported,
    Turn {
        turn_id: String,
    },
    Waiting {
        waiting: bool,
    },
    StopFailed,
    CheckHistory,
    Stopped,
    Delta {
        item_id: String,
        delta: String,
    },
    Message {
        item_id: String,
        text: String,
    },
    Completed,
    Failed {
        reason: Failure,
    },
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
    ExpiredApproval,
    NoReply,
    Timeout,
    #[serde(untagged)]
    #[cfg_attr(test, schemars(skip))]
    Profile(crate::profile::Problem),
}

type Reply = oneshot::Sender<Result<Value, Failure>>;

pub(super) enum Command {
    Send(Box<Submission>),
    Stop(u64),
    Decide {
        attempt: u64,
        token: Uuid,
        allow: bool,
        reply: oneshot::Sender<Result<(), Failure>>,
    },
    Read {
        method: &'static str,
        params: Value,
        reply: Reply,
    },
}

pub(super) struct Submission {
    attempt: u64,
    target: Target,
    thread: Option<String>,
    text: String,
    images: Vec<String>,
    sink: EventSink,
}

impl Submission {
    pub fn new(
        target: Target,
        attempt: u64,
        thread: Option<String>,
        text: String,
        images: Vec<String>,
        report: impl Fn(Event) + Send + 'static,
    ) -> Self {
        Self {
            target,
            attempt,
            thread,
            text,
            images,
            sink: EventSink(Some(Box::new(report))),
        }
    }
}

struct EventSink(Option<Box<dyn Fn(Event) + Send>>);

impl EventSink {
    fn send(&self, event: Event) {
        if let Some(report) = &self.0 {
            report(event);
        }
    }

    fn end(mut self, terminal: Event) {
        if let Some(report) = self.0.take() {
            report(terminal);
        }
    }

    fn finish(self, result: Result<(), Failure>) {
        self.end(match result {
            Ok(()) => Event::Completed,
            Err(reason) => Event::Failed { reason },
        });
    }
}

impl Drop for EventSink {
    fn drop(&mut self) {
        self.send(Event::Failed {
            reason: Failure::Offline,
        });
    }
}

struct Opening {
    attempt: u64,
    route: Route,
    text: String,
    images: Vec<String>,
    sink: EventSink,
    since: Instant,
}

enum Interrupt {
    None,
    WaitingForTurn,
    Sent { request: u64, since: Instant },
    Accepted { since: Instant },
}

struct Turn {
    attempt: u64,
    sink: EventSink,
    request: u64,
    since: Instant,
    id: Option<String>,
    early: Vec<Value>,
    replied: bool,
    approvals: Approvals,
    finalized: HashMap<String, String>,
    interrupt: Interrupt,
}

impl Turn {
    fn message(&mut self, item: &Value) {
        if item["type"] != "agentMessage" {
            return;
        }
        if let (Some(id), Some(text)) = (item["id"].as_str(), item["text"].as_str())
            && self.finalized.get(id).is_none_or(|old| old != text)
        {
            self.replied |= !text.is_empty();
            self.finalized.insert(id.to_owned(), text.to_owned());
            self.sink.send(Event::Message {
                item_id: id.to_owned(),
                text: text.to_owned(),
            });
        }
    }

    fn stop_failed(&mut self) {
        self.interrupt = Interrupt::None;
        self.sink.send(Event::StopFailed);
    }
}

#[derive(Default)]
struct Session {
    sequence: u64,
    known_threads: HashSet<String>,
    opening: HashMap<u64, Opening>,
    cancelled_starts: HashMap<u64, (Instant, Route)>,
    turns: HashMap<String, Turn>,
    server_requests: HashSet<String>,
    outbox: VecDeque<Value>,
    unsupported: bool,
    reads: HashMap<u64, (Instant, Reply)>,
}

impl Session {
    fn next_request_id(&mut self) -> u64 {
        self.sequence += 1;
        INITIALIZE_ID + self.sequence
    }

    fn command(&mut self, command: Command, executable: &Path) -> Option<Value> {
        match command {
            Command::Send(request) => self.submit(*request, executable),
            Command::Stop(attempt) => self.stop(attempt),
            Command::Decide {
                attempt,
                token,
                allow,
                reply,
            } => {
                let frame = self
                    .turns
                    .values_mut()
                    .find(|turn| {
                        turn.attempt == attempt && matches!(turn.interrupt, Interrupt::None)
                    })
                    .and_then(|turn| turn.approvals.decide(token, allow, &turn.sink));
                let _ = reply.send(frame.as_ref().map(|_| ()).ok_or(Failure::ExpiredApproval));
                frame
            }
            Command::Read {
                method,
                params,
                reply,
            } => {
                let id = self.next_request_id();
                self.reads.insert(id, (Instant::now(), reply));
                Some(json!({ "id": id, "method": method, "params": params }))
            }
        }
    }

    fn submit(&mut self, request: Submission, executable: &Path) -> Option<Value> {
        let Submission {
            target,
            attempt,
            thread,
            text,
            images,
            sink,
        } = request;
        if (text.trim().is_empty() && images.is_empty()) || text.len() > 1024 * 1024 {
            sink.finish(Err(Failure::InvalidMessage));
            return None;
        }
        if self.opening.values().any(|o| {
            o.attempt == attempt || thread.is_some() && o.route.previous() == thread.as_deref()
        }) || self.turns.values().any(|t| t.attempt == attempt)
            || thread
                .as_ref()
                .is_some_and(|id| self.turns.contains_key(id))
        {
            sink.finish(Err(Failure::Busy));
            return None;
        }
        let id = self.next_request_id();
        let (route, frame) = Route::prepare(target, executable, thread, id);
        self.opening.insert(
            id,
            Opening {
                attempt,
                route,
                text,
                images,
                sink,
                since: Instant::now(),
            },
        );
        Some(frame)
    }

    fn opened(&mut self, open: Opening, response: &Value) -> Option<Value> {
        let new_thread = open.route.previous().is_none();
        let (thread, model) = match open.route.receive(response) {
            Err(reason) => {
                open.sink.finish(Err(reason));
                return None;
            }
            Ok(Next::Resume { route, params }) => {
                let id = self.next_request_id();
                self.opening.insert(
                    id,
                    Opening {
                        route,
                        since: Instant::now(),
                        ..open
                    },
                );
                return Some(json!({"method":"thread/resume", "id":id, "params":params}));
            }
            Ok(Next::Ready { thread, model }) => (thread, model),
        };
        let Opening {
            attempt,
            text,
            images,
            sink,
            ..
        } = open;
        if new_thread && self.known_threads.contains(&thread) {
            sink.finish(Err(Failure::WrongTarget));
            return None;
        }
        self.known_threads.insert(thread.clone());
        let request = self.next_request_id();
        sink.send(Event::Started {
            thread_id: thread.clone(),
            policy: Policy::from_response(response),
        });
        self.turns.insert(
            thread.clone(),
            Turn {
                attempt,
                sink,
                request,
                since: Instant::now(),
                id: None,
                early: Vec::new(),
                replied: false,
                approvals: Approvals::default(),
                finalized: HashMap::new(),
                interrupt: Interrupt::None,
            },
        );
        let mut input = Vec::new();
        if !text.is_empty() {
            input.push(json!({"type":"text","text":text}));
        }
        input.extend(
            images
                .into_iter()
                .map(|url| json!({"type":"image","url":url})),
        );
        Some(json!({"method":"turn/start", "id":request, "params":{
            "threadId":thread, "model":model, "input":input
        }}))
    }

    fn stop(&mut self, attempt: u64) -> Option<Value> {
        if let Some((&request, _)) = self.opening.iter().find(|(_, o)| o.attempt == attempt) {
            let open = self.opening.remove(&request)?;
            if open.route.previous().is_none() {
                // Keep only the route until the server identifies the unused thread.
                self.cancelled_starts
                    .insert(request, (Instant::now(), open.route));
            }
            open.sink.end(Event::Stopped);
            return None;
        }
        let (thread, turn) = self.turns.iter_mut().find(|(_, t)| t.attempt == attempt)?;
        if !matches!(turn.interrupt, Interrupt::None) {
            return None;
        }
        self.outbox.extend(turn.approvals.cancel(&turn.sink));
        turn.interrupt = Interrupt::WaitingForTurn;
        let thread = thread.clone();
        self.interrupt(&thread)
    }

    fn interrupt(&mut self, thread: &str) -> Option<Value> {
        let turn = self.turns.get(thread)?;
        if !matches!(turn.interrupt, Interrupt::WaitingForTurn) {
            return None;
        }
        let turn_id = turn.id.clone()?;
        let id = self.next_request_id();
        self.turns.get_mut(thread)?.interrupt = Interrupt::Sent {
            request: id,
            since: Instant::now(),
        };
        Some(
            json!({"id":id,"method":"turn/interrupt","params":{"threadId":thread,"turnId":turn_id}}),
        )
    }

    fn receive(&mut self, mut message: Value) -> Option<Value> {
        if message.get("method").is_some() {
            if let Some(id) = message.get("id")
                && !self.server_requests.insert(id.to_string())
            {
                return None;
            }
            self.notification(message);
            return self.outbox.pop_front();
        }
        let request = message["id"].as_u64()?;
        if let Some((_, reply)) = self.reads.remove(&request) {
            let _ = reply.send(
                message
                    .get_mut("result")
                    .map(Value::take)
                    .ok_or(Failure::ThreadUnavailable),
            );
            return None;
        }
        if let Some((_, route)) = self.cancelled_starts.remove(&request) {
            let thread = route.unused_thread(&message)?;
            if self.known_threads.contains(&thread)
                || self
                    .opening
                    .values()
                    .any(|o| o.route.previous() == Some(thread.as_str()))
            {
                return None;
            }
            // Best effort only. Never retry cleanup against a later session.
            return Some(
                json!({"id": self.next_request_id(), "method":"thread/delete",
                "params":{"threadId":thread}}),
            );
        }
        if let Some(turn) = self.turns.values_mut().find(
            |turn| matches!(turn.interrupt, Interrupt::Sent { request: id, .. } if id == request),
        ) {
            if message.get("error").is_some() || message.get("result").is_none() {
                turn.stop_failed();
            } else {
                turn.interrupt = Interrupt::Accepted {
                    since: Instant::now(),
                };
            }
            return None;
        }
        if let Some(open) = self.opening.remove(&request) {
            return self.opened(open, &message);
        }
        let (thread, turn) = self
            .turns
            .iter_mut()
            .find(|(_, t)| t.request == request && t.id.is_none())?;
        let Some(id) = message["result"]["turn"]["id"].as_str() else {
            let thread = thread.clone();
            self.turns
                .remove(&thread)?
                .sink
                .finish(Err(Failure::RequestFailed));
            return None;
        };
        let thread = thread.clone();
        turn.id = Some(id.to_owned());
        turn.sink.send(Event::Turn {
            turn_id: id.to_owned(),
        });
        for event in std::mem::take(&mut turn.early) {
            self.notification(event);
        }
        self.interrupt(&thread).or_else(|| self.outbox.pop_front())
    }

    fn notification(&mut self, event: Value) {
        let params = &event["params"];
        let thread = params["threadId"].as_str().unwrap_or_default();
        let request = event.get("id").is_some();
        let resolved = event["method"] == "serverRequest/resolved" && !request;
        if resolved {
            // A delayed request cannot reopen a callback that Codex already closed.
            self.server_requests.insert(params["requestId"].to_string());
        }
        let Some(turn) = self.turns.get_mut(thread) else {
            if request {
                self.unsupported = true;
                self.outbox.push_back(approval::reject(&event));
            }
            return;
        };
        if resolved {
            let id = &params["requestId"];
            turn.early.retain(|event| event.get("id") != Some(id));
            turn.approvals.resolved(id, &turn.sink);
            return;
        }
        if event["method"] == "thread/status/changed" && !request {
            let waiting = Activity::from_status(&params["status"]) == Some(Activity::Approval);
            turn.sink.send(Event::Waiting { waiting });
            return;
        }
        let Some(turn_id) = turn.id.as_deref() else {
            if request && params["turnId"].is_null() {
                turn.sink.send(Event::Unsupported);
                self.outbox.push_back(approval::reject(&event));
            } else {
                turn.early.push(event);
            }
            return;
        };
        if request {
            if (params["turnId"] == turn_id || params["turnId"].is_null())
                && matches!(turn.interrupt, Interrupt::None)
            {
                if params["turnId"] == turn_id
                    && let Some(prompt) = turn.approvals.offer(&event)
                {
                    turn.sink.send(Event::Approval { prompt });
                    return;
                }
                turn.sink.send(Event::Unsupported);
            }
            self.outbox.push_back(approval::reject(&event));
            return;
        }
        let method = event["method"].as_str();
        if method == Some("turn/completed") {
            if params["turn"]["id"] != turn_id {
                return;
            }
            let mut turn = self.turns.remove(thread).unwrap();
            if let Some(items) = params["turn"]["items"].as_array() {
                for item in items {
                    turn.message(item);
                }
            }
            let outcome = params["turn"]["status"].as_str().and_then(turn_outcome);
            if outcome == Some(Outcome::Stopped) {
                turn.sink.end(Event::Stopped);
                return;
            }
            let result = if outcome != Some(Outcome::Completed) {
                Err(Failure::RequestFailed)
            } else if !turn.replied {
                Err(Failure::NoReply)
            } else {
                Ok(())
            };
            turn.sink.finish(result);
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
                    && !turn.finalized.contains_key(id)
                {
                    turn.replied |= !delta.is_empty();
                    turn.sink.send(Event::Delta {
                        item_id: id.to_owned(),
                        delta: delta.to_owned(),
                    });
                }
            }
            Some("item/started") => turn.approvals.started(item),
            Some("item/completed") => {
                turn.approvals.completed(item, &turn.sink);
                turn.message(item);
            }
            _ => {}
        }
    }

    fn expire(&mut self) {
        self.cancelled_starts
            .retain(|_, (since, _)| since.elapsed() < REQUEST_TIMEOUT);
        for (_, (_, reply)) in self
            .reads
            .extract_if(|_, (since, _)| since.elapsed() >= REQUEST_TIMEOUT)
        {
            let _ = reply.send(Err(Failure::Timeout));
        }
        for turn in self.turns.values_mut() {
            if matches!(turn.interrupt, Interrupt::Sent { since, .. } if since.elapsed() >= REQUEST_TIMEOUT)
            {
                turn.stop_failed();
            }
        }
        for (_, open) in self
            .opening
            .extract_if(|_, o| o.since.elapsed() >= REQUEST_TIMEOUT)
        {
            open.sink.finish(Err(Failure::Timeout));
        }
        for (_, turn) in self.turns.extract_if(|_, t| match t.interrupt {
            Interrupt::Accepted { since } => since.elapsed() >= INTERRUPT_COMPLETION_GRACE,
            _ => t.id.is_none() && t.since.elapsed() >= REQUEST_TIMEOUT,
        }) {
            if matches!(turn.interrupt, Interrupt::Accepted { .. }) {
                turn.sink.end(Event::CheckHistory);
            } else {
                turn.sink.finish(Err(Failure::Timeout));
            }
        }
    }
}

pub(super) async fn serve(
    input: &mut (impl AsyncWrite + Unpin),
    output: &mut BufReader<impl AsyncRead + Unpin>,
    mut queue: mpsc::Receiver<Command>,
    executable: &Path,
    unsupported: impl Fn(),
) -> Result<(), ConnectionError> {
    let mut state = Session::default();
    let mut line = Vec::new();
    let mut check = interval(Duration::from_secs(1));
    loop {
        // read_until preserves a partially read frame if another branch wins.
        let mut limited = (&mut *output).take((MAX_FRAME_BYTES - line.len()) as u64);
        let outgoing = tokio::select! {
            request = queue.recv() => match request {
                Some(request) => state.command(request, executable),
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
        if std::mem::take(&mut state.unsupported) {
            unsupported();
        }
        for frame in outgoing.into_iter().chain(state.outbox.drain(..)) {
            input.write_all(format!("{frame}\n").as_bytes()).await?;
        }
    }
}

#[cfg(test)]
mod tests;
