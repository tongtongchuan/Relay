mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::message;
use relay_lib::codex::process::CodexLaunch;
use relay_lib::codex::{CodexCatalog, ProcessCodexEngine};
use relay_lib::core::errors::{CoreError, codes};
use relay_lib::core::events::{CoreEvent, CoreEventSink, NotificationKind, ThreadEvent};
use relay_lib::core::model::{
    ApprovalPreset, Attachment, CodexProbe, ConversationTarget, DeliveryIntent, DraftApproval,
    DraftInput, DraftOptions, PendingRequestKind, PendingResponse, ProjectAddResult,
    QuestionAnswer, QueuePause, SendOutcome, SessionScope, SettingsUpdate, ThreadLifecycleStatus,
    ThreadOptions, ThreadSnapshot, TimelineItemKind,
};
use relay_lib::core::runtime::RuntimeService;
use relay_lib::store::Store;
use serde_json::Value;
use tempfile::TempDir;

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl CoreEventSink for RecordingSink {
    fn emit(&self, event: CoreEvent) {
        self.events.lock().unwrap().push(event);
    }
}

impl RecordingSink {
    fn events(&self) -> Vec<CoreEvent> {
        self.events.lock().unwrap().clone()
    }

    fn app_notifications(&self) -> Vec<relay_lib::core::events::AppNotification> {
        self.events()
            .into_iter()
            .filter_map(|event| match event {
                CoreEvent::Notification { notification } => Some(notification),
                _ => None,
            })
            .collect()
    }
}

struct Harness {
    _dir: TempDir,
    store: Arc<Store>,
    runtime: RuntimeService,
    sink: Arc<RecordingSink>,
    project_id: i64,
    state_dir: PathBuf,
    log_path: PathBuf,
}

fn python_program() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from("python")
    } else {
        PathBuf::from("python3")
    }
}

fn fixture_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake_app_server.py")
}

fn ready_probe() -> CodexProbe {
    CodexProbe::ready(
        "fake-codex".to_string(),
        "0.179.0".to_string(),
        Some("Logged in".to_string()),
    )
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

async fn harness(scenario: &str) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("project");
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&project_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    let log_path = dir.path().join("fake-codex.jsonl");

    let store = Arc::new(Store::open_in_memory().unwrap());
    let canonical = project_dir.canonicalize().unwrap();
    let ProjectAddResult::Added { project } = store
        .add_project(
            canonical.to_str().unwrap(),
            Some("Fixture project"),
            None,
            now_ms(),
        )
        .unwrap()
    else {
        panic!("expected a unique project")
    };

    let launch = CodexLaunch::custom(
        python_program(),
        vec![fixture_script().to_string_lossy().into_owned()],
        None,
    )
    .with_env("PYTHONUNBUFFERED", "1")
    .with_env("RELAY_FAKE_SCENARIO", scenario)
    .with_env(
        "RELAY_FAKE_STATE_DIR",
        state_dir.to_string_lossy().into_owned(),
    )
    .with_env("RELAY_FAKE_LOG", log_path.to_string_lossy().into_owned());
    let engine = Arc::new(ProcessCodexEngine::with_test_launch(
        launch,
        Some(ready_probe()),
    ));
    let sink = Arc::new(RecordingSink::default());
    let runtime = RuntimeService::new(store.clone(), engine, sink.clone());

    Harness {
        _dir: dir,
        store,
        runtime,
        sink,
        project_id: project.id,
        state_dir,
        log_path,
    }
}

async fn wait_snapshot(
    runtime: &RuntimeService,
    thread_id: &str,
    description: &str,
    predicate: impl Fn(&ThreadSnapshot) -> bool,
) -> ThreadSnapshot {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(snapshot) = runtime.snapshot(thread_id).await
            && predicate(&snapshot)
        {
            return snapshot;
        }
        if Instant::now() >= deadline {
            let last = runtime.snapshot(thread_id).await;
            panic!("timed out waiting for {description}; last snapshot: {last:#?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn assistant_texts(snapshot: &ThreadSnapshot) -> Vec<String> {
    snapshot
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            TimelineItemKind::AssistantMessage { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn log_messages(path: &Path) -> Vec<Value> {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    content
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|entry| entry.get("message").cloned())
        .collect()
}

fn requests(path: &Path, method: &str) -> Vec<Value> {
    log_messages(path)
        .into_iter()
        .filter(|message| {
            message.get("method").and_then(Value::as_str) == Some(method)
                && message.get("id").is_some()
        })
        .collect()
}

async fn wait_for_requests(path: &Path, method: &str, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while requests(path, method).len() < count {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {count} {method} request(s)"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn client_responses(path: &Path, id: i64) -> Vec<Value> {
    log_messages(path)
        .into_iter()
        .filter(|message| {
            message.get("method").is_none() && message.get("id").and_then(Value::as_i64) == Some(id)
        })
        .collect()
}

fn thread_state_path(state_dir: &Path, thread_id: &str) -> PathBuf {
    state_dir.join(format!("{thread_id}.json"))
}

#[tokio::test]
async fn start_thread_streams_timeline_and_resume_keeps_history() {
    let harness = harness("complete").await;
    harness
        .store
        .update_settings(&SettingsUpdate {
            default_approval_preset: Some(ApprovalPreset::ReadOnly),
            ..Default::default()
        })
        .unwrap();
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("hello world"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();

    let finished = wait_snapshot(&harness.runtime, &thread_id, "completed turn", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
            && assistant_texts(snapshot)
                .iter()
                .any(|text| text.contains("Echo: hello world"))
    })
    .await;
    assert!(finished
        .items
        .iter()
        .any(|item| matches!(&item.kind, TimelineItemKind::UserMessage { text, .. } if text == "hello world")));
    assert!(finished.queue.is_empty());

    let start_calls = requests(&harness.log_path, "thread/start");
    assert_eq!(start_calls.len(), 1);
    assert_eq!(start_calls[0]["params"]["approvalPolicy"], "on-request");
    assert_eq!(start_calls[0]["params"]["approvalsReviewer"], "user");
    assert_eq!(start_calls[0]["params"]["sandbox"], "read-only");

    let turn_calls = requests(&harness.log_path, "turn/start");
    assert_eq!(turn_calls.len(), 1);
    assert_eq!(turn_calls[0]["params"]["approvalPolicy"], "on-request");
    assert_eq!(turn_calls[0]["params"]["approvalsReviewer"], "user");
    assert_eq!(turn_calls[0]["params"]["sandboxPolicy"]["type"], "readOnly");

    let events = harness.sink.events();
    let thread_events: Vec<u64> = events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Thread {
                thread_id: id, seq, ..
            } if id == &thread_id => Some(*seq),
            _ => None,
        })
        .collect();
    assert!(thread_events.windows(2).all(|pair| pair[1] > pair[0]));

    let last_seq_before_close = harness
        .sink
        .events()
        .into_iter()
        .filter_map(|event| match event {
            CoreEvent::Thread {
                thread_id: id, seq, ..
            } if id == thread_id => Some(seq),
            _ => None,
        })
        .max()
        .unwrap();
    harness.runtime.close_thread(&thread_id).await.unwrap();
    let reopened = harness.runtime.open_thread(&thread_id).await.unwrap();
    assert!(reopened.seq > last_seq_before_close);
    assert!(harness.sink.events().into_iter().any(|event| matches!(
        event,
        CoreEvent::Thread {
            thread_id: id,
            seq,
            event,
        } if id == thread_id
            && seq == reopened.seq
            && matches!(event.as_ref(), ThreadEvent::Snapshot { .. })
    )));
    assert!(reopened
        .items
        .iter()
        .any(|item| matches!(&item.kind, TimelineItemKind::AssistantMessage { text } if text.contains("Echo: hello world"))));
    assert!(!requests(&harness.log_path, "thread/resume").is_empty());
    assert!(!requests(&harness.log_path, "thread/read").is_empty());
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn approval_request_is_emitted_and_response_completes_turn() {
    let harness = harness("approval").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("run a command"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();

    let waiting = wait_snapshot(
        &harness.runtime,
        &thread_id,
        "pending command approval",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::WaitingApproval
                && snapshot.pending_requests.len() == 1
        },
    )
    .await;
    let pending = waiting.pending_requests[0].clone();
    assert!(matches!(
        &pending.kind,
        PendingRequestKind::CommandApproval {
            command,
            decisions,
            ..
        } if command == "echo hi"
            && decisions.iter().any(|choice| choice.id == "accept")
            && decisions.iter().any(|choice| choice.id == "acceptForSession")
            && decisions.iter().any(|choice| choice.id == "decline")
    ));
    assert!(
        harness
            .sink
            .app_notifications()
            .iter()
            .any(|notification| notification.kind == NotificationKind::Approval)
    );

    harness
        .runtime
        .respond(
            &thread_id,
            &pending.request_id,
            PendingResponse::Approval {
                decision: "accept".to_string(),
            },
        )
        .await
        .unwrap();

    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "approved turn completion",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::Idle
                && assistant_texts(snapshot)
                    .iter()
                    .any(|text| text.contains("Approval response: accept"))
        },
    )
    .await;

    let responses = client_responses(&harness.log_path, 900);
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0]["result"]["decision"], "accept");
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn optional_question_keeps_running_through_a_status_event_and_resync_without_notifying() {
    let h = harness("optional_question").await;
    let id = start_with_model(&h, "gpt-5").await;
    let snapshot = wait_snapshot(&h.runtime, &id, "question and status flag", |s| {
        s.title.as_deref() == Some("question sent")
    })
    .await;
    assert_eq!(snapshot.status, ThreadLifecycleStatus::Running);
    assert_eq!(snapshot.pending_requests.len(), 1);
    let synced = h.runtime.resync_thread(&id).await.unwrap();
    assert_eq!(synced.status, ThreadLifecycleStatus::Running);
    assert_eq!(synced.pending_requests.len(), 1);
    assert!(h.sink.app_notifications().is_empty());
    assert!(
        !h.sink
            .events()
            .iter()
            .any(|e| matches!(e, CoreEvent::Thread { event, .. }
        if event.pending_count() == Some(1)))
    );
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn user_question_response_is_sent() {
    let harness = harness("question").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("ask me"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();

    let waiting = wait_snapshot(
        &harness.runtime,
        &thread_id,
        "pending user question",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::WaitingInput
                && snapshot.pending_requests.len() == 1
        },
    )
    .await;
    let pending = waiting.pending_requests[0].clone();
    assert_eq!(
        harness.sink.app_notifications()[0].kind,
        NotificationKind::UserInput
    );
    assert!(matches!(
        &pending.kind,
        PendingRequestKind::UserInput { questions, .. }
            if questions.len() == 1 && questions[0].id == "target"
    ));

    harness
        .runtime
        .respond(
            &thread_id,
            &pending.request_id,
            PendingResponse::UserInput {
                answers: vec![QuestionAnswer {
                    question_id: "target".to_string(),
                    answers: vec!["dev".to_string()],
                }],
            },
        )
        .await
        .unwrap();

    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "answered question completion",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::Idle
                && assistant_texts(snapshot)
                    .iter()
                    .any(|text| text.contains("Target: dev"))
        },
    )
    .await;
    let responses = client_responses(&harness.log_path, 901);
    assert_eq!(responses.len(), 1);
    assert_eq!(
        responses[0]["result"]["answers"]["target"]["answers"][0],
        "dev"
    );
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn rename_after_exit_updates_the_retained_snapshot_and_emits_the_new_title() {
    let h = harness("lost_queue_reply").await;
    let runtime = &h.runtime;
    let id = runtime
        .start_thread(&ConversationTarget::project(h.project_id), message("first"))
        .await
        .unwrap()
        .thread_id;
    runtime.rename(&id, "Original").await.unwrap();
    // The fixture exits when the queued turn starts.
    runtime.send(&id, "second", &[]).await.unwrap();
    stop_and_resume(runtime, &id).await;
    let exited = wait_snapshot(runtime, &id, "process exit", |snapshot| {
        snapshot
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("exited unexpectedly"))
    })
    .await;
    assert_eq!(exited.title.as_deref(), Some("Original"));

    runtime.rename(&id, "  Renamed  ").await.unwrap();
    assert!(!runtime.is_live(&id).await);
    let retained = runtime.snapshot(&id).await.unwrap();
    assert_eq!(retained.title.as_deref(), Some("Renamed"));
    assert_eq!(retained.last_error, exited.last_error);
    assert_eq!(retained.seq, exited.seq + 1);
    assert!(h.sink.events().iter().any(|update| matches!(update,
        CoreEvent::Thread { thread_id, seq, event }
            if thread_id == &id && *seq == retained.seq
                && matches!(event.as_ref(), ThreadEvent::TitleChanged { title } if title == "Renamed")
    )));
    assert_eq!(
        runtime.open_thread(&id).await.unwrap().title,
        retained.title
    );
    runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn notification_uses_only_current_turn_and_ignores_duplicate_completions() {
    let h = harness("notification_turns").await;
    let rt = &h.runtime;
    let id = rt
        .start_thread(
            &ConversationTarget::project(h.project_id),
            message("private"),
        )
        .await
        .unwrap()
        .thread_id;
    wait_snapshot(rt, &id, "first reply", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    for text in ["empty", "failed"] {
        rt.send(&id, text, &[]).await.unwrap();
        wait_snapshot(rt, &id, text, |s| s.title.as_deref() == Some(text)).await;
    }
    let alerts = h.sink.app_notifications();
    assert_eq!(alerts.len(), 3);
    assert_eq!(alerts[0].body, "Echo: private");
    assert_eq!(alerts[1].kind, NotificationKind::TurnCompleted);
    assert_eq!(alerts[1].body, "The turn finished.");
    assert_eq!(alerts[2].kind, NotificationKind::TurnFailed);
    assert_eq!(alerts[2].body, "The turn failed.");
    rt.close_all().await.unwrap();
}

#[tokio::test]
async fn goal_notification_waits_for_completion_in_either_event_order() {
    for early in [true, false] {
        let h = harness("notification_turns").await;
        let rt = &h.runtime;
        let id = rt
            .start_thread(&ConversationTarget::project(h.project_id), message("seed"))
            .await
            .unwrap()
            .thread_id;
        wait_snapshot(rt, &id, "seed", |s| s.status == ThreadLifecycleStatus::Idle).await;
        rt.set_goal(&id, "Proceed").await.unwrap();
        rt.send(&id, "intermediate", &[]).await.unwrap();
        wait_snapshot(rt, &id, "intermediate", |s| {
            s.status == ThreadLifecycleStatus::Idle
        })
        .await;
        assert_eq!(h.sink.app_notifications().len(), 1);
        if !early {
            std::fs::write(h.state_dir.join("complete-goal"), "").unwrap();
        }
        let final_text = if early { "finish goal" } else { "last" };
        rt.send(&id, final_text, &[]).await.unwrap();
        wait_snapshot(rt, &id, "goal done", |s| {
            s.status == ThreadLifecycleStatus::Idle
                && s.goal.as_ref().is_some_and(|g| g.status == "complete")
        })
        .await;
        rt.resync_thread(&id).await.unwrap();
        let alerts = h.sink.app_notifications();
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[1].kind, NotificationKind::GoalCompleted);
        assert_eq!(alerts[1].body, format!("Echo: {final_text}"));
        rt.close_all().await.unwrap();
    }
}

#[tokio::test]
async fn interrupted_queue_waits_for_resume_and_sends_one_turn_at_a_time() {
    let harness = harness("hold_first").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("first message"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "active first turn",
        |snapshot| snapshot.active_turn_id.is_some(),
    )
    .await;

    let outcome = harness
        .runtime
        .send(&thread_id, "second message", &[])
        .await
        .unwrap();
    assert!(matches!(outcome, SendOutcome::Queued { .. }));
    harness
        .runtime
        .send(&thread_id, "third message", &[])
        .await
        .unwrap();
    let queued = harness.runtime.snapshot(&thread_id).await.unwrap();
    assert_eq!(queued.queue.len(), 2);

    let compact_error = harness
        .runtime
        .send(&thread_id, "/compact", &[])
        .await
        .unwrap_err();
    assert_eq!(compact_error.code, codes::THREAD_NOT_READY);
    assert_eq!(
        harness
            .runtime
            .snapshot(&thread_id)
            .await
            .unwrap()
            .queue
            .len(),
        2
    );

    harness.runtime.interrupt(&thread_id).await.unwrap();
    let runtime = &harness.runtime;
    let stopped = wait_snapshot(runtime, &thread_id, "interrupted", |s| {
        s.status == ThreadLifecycleStatus::Interrupted
    })
    .await;
    assert_eq!(stopped.queue[0].pause, Some(QueuePause::Stopped));
    assert!(harness.sink.app_notifications().is_empty());
    runtime.send(&thread_id, "manual", &[]).await.unwrap();
    let idle = wait_snapshot(runtime, &thread_id, "manual delivered", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    assert_eq!(idle.queue, stopped.queue);
    assert_eq!(requests(&harness.log_path, "turn/start").len(), 2);
    runtime.queue_resume(&thread_id, None).await.unwrap();
    wait_snapshot(runtime, &thread_id, "queue complete", |s| {
        s.status == ThreadLifecycleStatus::Idle && s.queue.is_empty()
    })
    .await;
    let starts = requests(&harness.log_path, "turn/start");
    assert_eq!(starts.len(), 4);
    let alerts = harness.sink.app_notifications();
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].kind, NotificationKind::TurnCompleted);
    assert_eq!(alerts[0].body, "Echo: manual");
    assert_eq!(alerts[1].kind, NotificationKind::QueueCompleted);
    assert_eq!(alerts[1].body, "Echo: third message");
    assert_eq!(starts[2]["params"]["input"][0]["text"], "second message");
    assert_eq!(starts[3]["params"]["input"][0]["text"], "third message");
    assert_ne!(
        starts[2]["params"]["clientUserMessageId"],
        starts[3]["params"]["clientUserMessageId"]
    );
    runtime.close_all().await.unwrap();
}

async fn stop_and_resume(runtime: &RuntimeService, id: &str) {
    runtime.interrupt(id).await.unwrap();
    wait_snapshot(runtime, id, "interrupted", |s| {
        s.status == ThreadLifecycleStatus::Interrupted
    })
    .await;
    runtime.queue_resume(id, None).await.unwrap();
}

#[tokio::test]
async fn closed_thread_keeps_queue_paused_within_the_app() {
    let harness = harness("hold_first").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("first"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(&harness.runtime, &thread_id, "active turn", |snapshot| {
        snapshot.active_turn_id.is_some()
    })
    .await;
    harness
        .runtime
        .send(&thread_id, "keep queued", &[])
        .await
        .unwrap();
    let starts_before = requests(&harness.log_path, "turn/start").len();

    harness.runtime.close_thread(&thread_id).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let starts_after_close = requests(&harness.log_path, "turn/start").len();
    assert_eq!(starts_before, starts_after_close);
    let reopened = harness.runtime.open_thread(&thread_id).await.unwrap();
    assert_eq!(reopened.queue.len(), 1);
    assert_eq!(reopened.queue[0].text, "keep queued");
    assert_eq!(reopened.status, ThreadLifecycleStatus::Interrupted);
    tokio::time::sleep(Duration::from_millis(250)).await;
    let starts_after = requests(&harness.log_path, "turn/start").len();
    assert_eq!(starts_before, starts_after);
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn steer_sends_expected_turn_and_completes() {
    let harness = harness("steer_complete").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("initial"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    let active = wait_snapshot(&harness.runtime, &thread_id, "active turn", |snapshot| {
        snapshot.active_turn_id.is_some()
    })
    .await;
    let active_turn_id = active.active_turn_id.clone().unwrap();

    harness
        .runtime
        .steer(&thread_id, "adjust course", &[], "turn-1")
        .await
        .unwrap();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "steered completion",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::Idle
                && assistant_texts(snapshot)
                    .iter()
                    .any(|text| text.contains("Steered:"))
        },
    )
    .await;
    let steers = requests(&harness.log_path, "turn/steer");
    assert_eq!(steers.len(), 1);
    assert_eq!(steers[0]["params"]["expectedTurnId"], active_turn_id);
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn compact_is_intercepted_and_leaves_one_marker() {
    let harness = harness("complete").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("hello"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(&harness.runtime, &thread_id, "idle", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
    })
    .await;
    let outcome = harness
        .runtime
        .send(&thread_id, "  /compact  ", &[])
        .await
        .unwrap();
    assert_eq!(outcome, SendOutcome::Compacted);
    let compacted = wait_snapshot(&harness.runtime, &thread_id, "compact marker", |snapshot| {
        snapshot
            .items
            .iter()
            .filter(|item| matches!(item.kind, TimelineItemKind::ContextCompaction))
            .count()
            == 1
    })
    .await;
    assert_eq!(
        compacted
            .items
            .iter()
            .filter(|item| matches!(item.kind, TimelineItemKind::ContextCompaction))
            .count(),
        1
    );
    let starts = requests(&harness.log_path, "turn/start");
    assert_eq!(starts.len(), 1);
    assert!(
        !starts[0]["params"]["input"]
            .to_string()
            .contains("/compact")
    );
    assert_eq!(requests(&harness.log_path, "thread/compact/start").len(), 1);
    harness.runtime.close_all().await.unwrap();
}

const TEXT_ONLY: &str = "gpt-5-mini";

fn image() -> Attachment {
    Attachment {
        id: "image".into(),
        path: "/tmp/image.png".into(),
        name: Some("image.png".into()),
        mime_type: Some("image/png".into()),
    }
}

fn sent_images(request: &Value) -> usize {
    let input = request["params"]["input"].as_array().unwrap();
    input
        .iter()
        .filter(|item| item["type"] == "localImage")
        .count()
}

async fn start_with_model(harness: &Harness, model: &str) -> String {
    let options = DraftOptions {
        model: Some(model.into()),
        ..Default::default()
    };
    start_with_options(harness, options).await
}

async fn start_with_options(harness: &Harness, options: DraftOptions) -> String {
    let draft = DraftInput {
        options,
        ..message("first")
    };
    let started = harness
        .runtime
        .start_thread(&ConversationTarget::project(harness.project_id), draft)
        .await
        .unwrap();
    wait_snapshot(&harness.runtime, &started.thread_id, "active turn", |s| {
        s.active_turn_id.is_some()
    })
    .await;
    started.thread_id
}

async fn choose_model(harness: &Harness, thread_id: &str, model: &str) {
    let options = ThreadOptions {
        model: Some(model.into()),
        ..Default::default()
    };
    harness
        .runtime
        .set_options(thread_id, options)
        .await
        .unwrap();
}

fn notices(harness: &Harness) -> Vec<(String, bool)> {
    let events = harness.sink.events().into_iter();
    events
        .filter_map(|event| match event {
            CoreEvent::Thread { event, .. } => match *event {
                ThreadEvent::Notice {
                    message,
                    will_retry,
                } => Some((message, will_retry)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_notice_says_whether_codex_tries_again() {
    let harness = harness("retry").await;
    let started = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("hello"),
        )
        .await
        .unwrap();
    wait_snapshot(&harness.runtime, &started.thread_id, "idle", |s| {
        s.status == ThreadLifecycleStatus::Idle && !assistant_texts(s).is_empty()
    })
    .await;
    assert_eq!(
        notices(&harness),
        [("Reconnecting... 1/5".to_string(), true)]
    );
    harness.runtime.close_all().await.unwrap();
}

// Codex drops images for a model that reads text only, without telling anybody.
#[tokio::test]
async fn a_first_message_with_images_needs_a_model_that_reads_them() {
    let harness = harness("complete").await;
    let draft = |model: &str| DraftInput {
        attachments: vec![image()],
        options: DraftOptions {
            model: Some(model.into()),
            ..Default::default()
        },
        ..message("look")
    };
    harness
        .store
        .save_draft(
            &ConversationTarget::project(harness.project_id),
            draft(TEXT_ONLY),
            now_ms(),
        )
        .unwrap();

    let error = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            draft(TEXT_ONLY),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::IMAGES_UNSUPPORTED);
    assert!(requests(&harness.log_path, "turn/start").is_empty());
    let kept = harness
        .store
        .get_draft(&ConversationTarget::project(harness.project_id))
        .unwrap();
    assert_eq!(kept.unwrap().input.attachments, vec![image()]);

    harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            draft("gpt-5"),
        )
        .await
        .unwrap();
    let turns = requests(&harness.log_path, "turn/start");
    assert_eq!(turns.iter().map(sent_images).collect::<Vec<_>>(), [1]);
    harness.runtime.close_all().await.unwrap();
}

// A rejected model edit must not change which images can be steered.
#[tokio::test]
async fn steering_with_images_checks_the_model_of_the_active_turn() {
    for (active, chosen, delivered) in [(TEXT_ONLY, "gpt-5", false), ("gpt-5", TEXT_ONLY, true)] {
        let harness = harness("hold_first").await;
        let thread_id = start_with_model(&harness, active).await;
        assert_eq!(
            harness
                .runtime
                .set_options(
                    &thread_id,
                    ThreadOptions {
                        model: Some(chosen.into()),
                        ..Default::default()
                    }
                )
                .await
                .unwrap_err()
                .code,
            codes::OPTIONS_BUSY
        );

        let result = harness
            .runtime
            .steer(&thread_id, "look", &[image()], "turn-1")
            .await;
        let steers = requests(&harness.log_path, "turn/steer");
        if delivered {
            result.unwrap();
            assert_eq!(steers.iter().map(sent_images).collect::<Vec<_>>(), [1]);
        } else {
            assert_eq!(result.unwrap_err().code, codes::TURN_IMAGES_UNSUPPORTED);
            assert!(steers.is_empty());
            harness
                .runtime
                .steer(&thread_id, "text only", &[], "turn-1")
                .await
                .unwrap();
        }
        harness.runtime.close_all().await.unwrap();
    }
}

#[tokio::test]
async fn queued_images_block_the_head_until_explicit_resume_on_a_compatible_model() {
    let h = harness("hold_first").await;
    let id = start_with_model(&h, TEXT_ONLY).await;
    let mut file = image();
    file.path = h._dir.path().join("test.png").to_str().unwrap().to_string();
    std::fs::write(&file.path, "image").unwrap();
    h.runtime.send(&id, "image", &[file]).await.unwrap();
    h.runtime.send(&id, "plain", &[]).await.unwrap();
    stop_and_resume(&h.runtime, &id).await;
    let blocked = h.runtime.snapshot(&id).await.unwrap();
    assert_eq!(blocked.queue.len(), 2);
    assert_eq!(blocked.queue[0].pause, Some(QueuePause::Images));
    choose_model(&h, &id, "gpt-5").await;
    assert_eq!(requests(&h.log_path, "turn/start").len(), 1);
    h.runtime.queue_resume(&id, None).await.unwrap();
    wait_snapshot(&h.runtime, &id, "image then text", |s| {
        s.queue.is_empty() && s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    let turns = requests(&h.log_path, "turn/start");
    assert_eq!(turns.iter().map(sent_images).collect::<Vec<_>>(), [0, 1, 0]);
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn images_follow_the_model_that_codex_keeps() {
    let harness = harness("complete").await;
    let runtime = &harness.runtime;
    let started = runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("first"),
        )
        .await
        .unwrap();
    let thread_id = started.thread_id;
    let idle = |s: &ThreadSnapshot| s.status == ThreadLifecycleStatus::Idle;
    wait_snapshot(runtime, &thread_id, "first turn", idle).await;
    choose_model(&harness, &thread_id, TEXT_ONLY).await;
    runtime.send(&thread_id, "plain", &[]).await.unwrap();
    wait_snapshot(runtime, &thread_id, "second turn", idle).await;

    // Back to "Codex default": Relay names no model, so Codex goes on with the last one.
    runtime
        .set_options(&thread_id, ThreadOptions::default())
        .await
        .unwrap();
    let snapshot = runtime.snapshot(&thread_id).await.unwrap();
    assert_eq!(snapshot.effective_model.as_deref(), Some(TEXT_ONLY));
    let refused = runtime.send(&thread_id, "look", &[image()]).await;
    assert_eq!(refused.unwrap_err().code, codes::IMAGES_UNSUPPORTED);

    std::fs::write(harness.state_dir.join("hold"), "").unwrap();
    runtime.send(&thread_id, "again", &[]).await.unwrap();
    let refused = runtime
        .steer(&thread_id, "look", &[image()], "turn-3")
        .await;
    assert_eq!(refused.unwrap_err().code, codes::TURN_IMAGES_UNSUPPORTED);
    runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn goal_waits_for_queue_success_and_respects_pause_resume_edit_clear_and_completion() {
    for action in [
        "automatic",
        "pause",
        "rejected_pause",
        "resume",
        "edit",
        "clear",
        "complete",
    ] {
        let h = harness("steer_complete").await;
        let rt = &h.runtime;
        let id = start_with_model(&h, "gpt-5").await;
        rt.set_goal(&id, "Ship").await.unwrap();
        rt.send(&id, "queued", &[]).await.unwrap();
        rt.send(&id, "last", &[]).await.unwrap();
        assert_eq!(
            rt.snapshot(&id).await.unwrap().goal.unwrap().status,
            "paused"
        );
        match action {
            "pause" => rt.set_goal_paused(&id, true).await.unwrap(),
            "rejected_pause" => {
                let reject = h.state_dir.join("reject-goal");
                std::fs::write(&reject, "").unwrap();
                assert!(rt.set_goal_paused(&id, true).await.is_err());
                std::fs::remove_file(reject).unwrap();
            }
            "resume" => {
                rt.set_goal_paused(&id, true).await.unwrap();
                rt.set_goal_paused(&id, false).await.unwrap();
                assert_eq!(
                    rt.snapshot(&id).await.unwrap().goal.unwrap().status,
                    "paused"
                );
            }
            "edit" => {
                assert_eq!(rt.set_goal(&id, "Edited").await.unwrap().status, "paused");
            }
            "clear" => rt.clear_goal(&id).await.unwrap(),
            "complete" => std::fs::write(h.state_dir.join("complete-goal"), "").unwrap(),
            _ => {}
        }
        rt.steer(&id, "finish", &[], "turn-1").await.unwrap();
        let expected = match action {
            "pause" => Some("paused"),
            "clear" => None,
            "complete" => Some("complete"),
            _ => Some("active"),
        };
        let snapshot = wait_snapshot(rt, &id, action, |s| {
            s.status == ThreadLifecycleStatus::Idle
                && s.queue.is_empty()
                && s.goal.as_ref().map(|g| g.status.as_str()) == expected
        })
        .await;
        if action == "edit" {
            assert_eq!(snapshot.goal.unwrap().objective, "Edited");
        }
        assert_eq!(requests(&h.log_path, "turn/start").len(), 3);
        rt.close_all().await.unwrap();
    }
}

#[tokio::test]
async fn failed_turn_pauses_the_queue_and_cancels_automatic_goal_resume() {
    let h = harness("hold_first").await;
    let rt = &h.runtime;
    let id = start_with_model(&h, "gpt-5").await;
    rt.set_goal(&id, "Ship").await.unwrap();
    rt.send(&id, "queued", &[]).await.unwrap();
    finish_turn_without_notification(&h, &id);
    let path = thread_state_path(&h.state_dir, &id);
    let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    state["turns"][0]["status"] = "failed".into();
    std::fs::write(path, state.to_string()).unwrap();
    rt.resync_thread(&id).await.unwrap();
    assert_eq!(
        rt.snapshot(&id).await.unwrap().queue[0].pause,
        Some(QueuePause::Failed)
    );
    assert_eq!(requests(&h.log_path, "turn/start").len(), 1);
    rt.queue_resume(&id, None).await.unwrap();
    let finished = wait_snapshot(rt, &id, "queue complete", |s| {
        s.status == ThreadLifecycleStatus::Idle && s.queue.is_empty()
    })
    .await;
    assert_eq!(finished.goal.unwrap().status, "paused");
    let alerts = h.sink.app_notifications();
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].kind, NotificationKind::TurnFailed);
    assert_eq!(alerts[1].kind, NotificationKind::QueueCompleted);
    rt.close_all().await.unwrap();
}

#[tokio::test]
async fn manual_pause_and_wider_permissions_need_distinct_user_decisions() {
    let h = harness("steer_complete").await;
    let rt = &h.runtime;
    let id = start_with_options(
        &h,
        DraftOptions {
            approval_preset: Some(DraftApproval::Preset(ApprovalPreset::ReadOnly)),
            ..Default::default()
        },
    )
    .await;
    rt.send(&id, "queued", &[]).await.unwrap();
    rt.queue_pause(&id).await.unwrap();
    rt.steer(&id, "finish", &[], "turn-1").await.unwrap();
    wait_snapshot(rt, &id, "paused", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    rt.set_options(
        &id,
        ThreadOptions {
            approval_preset: ApprovalPreset::FullAccess,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    rt.queue_resume(&id, None).await.unwrap();
    let Some(QueuePause::Configuration { context }) =
        rt.snapshot(&id).await.unwrap().queue[0].pause.clone()
    else {
        panic!("missing warning")
    };
    assert_eq!(requests(&h.log_path, "turn/start").len(), 1);
    rt.queue_resume(&id, Some(context)).await.unwrap();
    wait_snapshot(rt, &id, "queue resumed", |s| s.queue.is_empty()).await;
    assert_eq!(requests(&h.log_path, "turn/start").len(), 2);
    rt.close_all().await.unwrap();
}

#[tokio::test]
async fn steering_checks_every_model_that_may_go_on_with_a_goal() {
    let harness = harness("steer_complete").await;
    let runtime = &harness.runtime;
    let thread_id = start_with_model(&harness, TEXT_ONLY).await;
    runtime.set_goal(&thread_id, "Ship").await.unwrap();
    assert_eq!(
        harness
            .runtime
            .set_options(
                &thread_id,
                ThreadOptions {
                    model: Some("gpt-5".into()),
                    ..Default::default()
                }
            )
            .await
            .unwrap_err()
            .code,
        codes::OPTIONS_BUSY
    );
    runtime.send(&thread_id, "queued", &[]).await.unwrap();
    std::fs::write(harness.state_dir.join("hold"), "").unwrap();
    runtime
        .steer(&thread_id, "finish", &[], "turn-1")
        .await
        .unwrap();
    wait_snapshot(runtime, &thread_id, "queued text", |s| {
        s.active_turn_id.as_deref() == Some("turn-2")
    })
    .await;

    let refused = runtime
        .steer(&thread_id, "look", &[image()], "turn-2")
        .await;
    assert_eq!(refused.unwrap_err().code, codes::TURN_IMAGES_UNSUPPORTED);
    runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn queued_text_waits_when_the_image_model_lookup_fails() {
    let h = harness("hold_first").await;
    let id = start_with_model(&h, "gpt-5").await;
    h.runtime.send(&id, "look", &[image()]).await.unwrap();
    h.runtime.send(&id, "plain", &[]).await.unwrap();
    std::fs::write(h.state_dir.join("no-models"), "").unwrap();
    stop_and_resume(&h.runtime, &id).await;
    let waiting = h.runtime.snapshot(&id).await.unwrap();
    assert_eq!(waiting.queue.len(), 2);
    assert_eq!(waiting.queue[0].pause, Some(QueuePause::Blocked));
    assert_eq!(requests(&h.log_path, "turn/start").len(), 1);
    h.runtime
        .queue_remove(&id, waiting.queue[0].id)
        .await
        .unwrap();
    assert_eq!(
        h.runtime.snapshot(&id).await.unwrap().queue[0].pause,
        Some(QueuePause::Blocked)
    );
    h.runtime.queue_resume(&id, None).await.unwrap();
    wait_snapshot(&h.runtime, &id, "plain delivered", |s| s.queue.is_empty()).await;
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn editing_the_options_after_an_exit_keeps_its_reason() {
    let harness = harness("lost_queue_reply").await;
    let thread_id = start_with_model(&harness, TEXT_ONLY).await;
    harness
        .runtime
        .send(&thread_id, "plain", &[])
        .await
        .unwrap();
    stop_and_resume(&harness.runtime, &thread_id).await;
    let exited = wait_snapshot(&harness.runtime, &thread_id, "process exit", |s| {
        s.last_error
            .as_deref()
            .is_some_and(|error| error.contains("exited unexpectedly"))
    })
    .await;

    choose_model(&harness, &thread_id, "gpt-5").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let edited = harness.runtime.snapshot(&thread_id).await.unwrap();
    assert_eq!(edited.last_error, exited.last_error);
    assert!(notices(&harness).is_empty());
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn goal_fork_and_plan_mode_round_trip() {
    let harness = harness("complete").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("original"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(&harness.runtime, &thread_id, "original idle", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
    })
    .await;

    let goal = harness
        .runtime
        .set_goal(&thread_id, "Ship Relay v1")
        .await
        .unwrap();
    assert_eq!(goal.objective, "Ship Relay v1");
    assert_eq!(
        harness
            .runtime
            .snapshot(&thread_id)
            .await
            .unwrap()
            .goal
            .unwrap()
            .objective,
        "Ship Relay v1"
    );
    harness.runtime.clear_goal(&thread_id).await.unwrap();
    assert!(
        harness
            .runtime
            .snapshot(&thread_id)
            .await
            .unwrap()
            .goal
            .is_none()
    );

    let options = ThreadOptions {
        model: Some("gpt-5".to_string()),
        thinking: Some("high".to_string()),
        approval_preset: relay_lib::core::model::ApprovalPreset::WorkspaceWrite,
        plan_mode: true,
    };
    harness
        .runtime
        .set_options(&thread_id, options.clone())
        .await
        .unwrap();
    harness
        .runtime
        .send(&thread_id, "plan this", &[])
        .await
        .unwrap();
    wait_snapshot(&harness.runtime, &thread_id, "plan turn done", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
    })
    .await;
    let starts = requests(&harness.log_path, "turn/start");
    let plan_start = starts.last().unwrap();
    assert_eq!(plan_start["params"]["collaborationMode"]["mode"], "plan");
    assert_eq!(
        plan_start["params"]["collaborationMode"]["settings"]["model"],
        "gpt-5"
    );
    assert_eq!(
        plan_start["params"]["collaborationMode"]["settings"]["reasoning_effort"],
        "high"
    );
    assert_eq!(plan_start["params"]["model"], "gpt-5");
    assert_eq!(plan_start["params"]["effort"], "high");
    assert_eq!(
        plan_start["params"]["sandboxPolicy"]["type"],
        "workspaceWrite"
    );

    let mut options_without_plan = options;
    options_without_plan.plan_mode = false;
    harness
        .runtime
        .set_options(&thread_id, options_without_plan)
        .await
        .unwrap();
    harness
        .runtime
        .send(&thread_id, "back to default", &[])
        .await
        .unwrap();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "default turn done",
        |snapshot| snapshot.status == ThreadLifecycleStatus::Idle,
    )
    .await;
    let starts = requests(&harness.log_path, "turn/start");
    assert_eq!(
        starts.last().unwrap()["params"]["collaborationMode"]["mode"],
        "default"
    );

    let forked = harness.runtime.fork(&thread_id).await.unwrap();
    assert_ne!(forked.thread_id, thread_id);
    assert!(
        assistant_texts(&forked)
            .iter()
            .any(|text| text.contains("Echo: original"))
    );
    let sessions = harness
        .store
        .list_sessions(
            Some(SessionScope::Project {
                project_id: harness.project_id,
            }),
            true,
        )
        .unwrap();
    let forked_session = sessions
        .iter()
        .find(|session| session.thread_id == forked.thread_id)
        .unwrap();
    assert_eq!(
        forked_session.forked_from.as_deref(),
        Some(thread_id.as_str())
    );
    harness.runtime.close_all().await.unwrap();
}

// A fork is a new thread, see `presets::thread_overrides`.
#[tokio::test]
async fn forks_start_read_only_unless_codex_decides() {
    let harness = harness("complete").await;
    for (preset, sandbox) in [
        (ApprovalPreset::CodexDefault, None),
        (ApprovalPreset::WorkspaceWrite, Some("read-only")),
        (ApprovalPreset::FullAccess, Some("read-only")),
    ] {
        let options = DraftOptions {
            approval_preset: Some(DraftApproval::Preset(preset)),
            ..Default::default()
        };
        let draft = DraftInput {
            options,
            ..message("original")
        };
        let original = harness
            .runtime
            .start_thread(&ConversationTarget::project(harness.project_id), draft)
            .await
            .unwrap();
        wait_snapshot(
            &harness.runtime,
            &original.thread_id,
            "original idle",
            |s| s.status == ThreadLifecycleStatus::Idle,
        )
        .await;
        let forked = harness.runtime.fork(&original.thread_id).await.unwrap();
        assert_eq!(forked.options.approval_preset, preset);
        let forks = requests(&harness.log_path, "thread/fork");
        let params = &forks.last().unwrap()["params"];
        assert_eq!(params.get("sandbox").and_then(Value::as_str), sandbox);
    }
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn first_turn_uses_submitted_options_and_reopening_keeps_them() {
    let harness = harness("complete").await;
    let options = DraftOptions {
        model: Some("gpt-5".into()),
        thinking: Some("high".into()),
        approval_preset: Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite)),
        plan_mode: true,
    };
    // The editor can send a newer selection before the debounced save fires.
    harness
        .store
        .save_draft(
            &ConversationTarget::project(harness.project_id),
            message("plan"),
            now_ms(),
        )
        .unwrap();
    let first = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            DraftInput {
                options: options.clone(),
                ..message("plan")
            },
        )
        .await
        .unwrap();
    let id = &first.thread_id;
    assert_eq!(
        first.options,
        options.resolve(ApprovalPreset::ReadOnly, None)
    );
    assert!(
        harness
            .store
            .get_draft(&ConversationTarget::project(harness.project_id))
            .unwrap()
            .is_none()
    );
    let starts = requests(&harness.log_path, "thread/start");
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0]["params"]["model"], "gpt-5");
    assert_eq!(
        starts[0]["params"]["config"]["model_reasoning_effort"],
        "high"
    );
    // The chosen sandbox goes with every turn, see `presets::thread_overrides`.
    assert_eq!(starts[0]["params"]["sandbox"], "read-only");
    assert_eq!(
        requests(&harness.log_path, "collaborationMode/list").len(),
        1
    );
    wait_snapshot(&harness.runtime, id, "first turn", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    harness.runtime.close_thread(id).await.unwrap();
    let reopened = harness.runtime.open_thread(id).await.unwrap();
    assert_eq!(reopened.options, first.options);
    let resumes = requests(&harness.log_path, "thread/resume");
    assert_eq!(
        resumes[0]["params"]["config"]["model_reasoning_effort"],
        "high"
    );
    harness.runtime.send(id, "continue", &[]).await.unwrap();
    let turns = requests(&harness.log_path, "turn/start");
    assert_eq!(turns.len(), 2);
    for turn in turns {
        let params = &turn["params"];
        assert_eq!(params["model"], "gpt-5");
        assert_eq!(params["effort"], "high");
        assert_eq!(params["sandboxPolicy"]["type"], "workspaceWrite");
        assert_eq!(params["collaborationMode"]["mode"], "plan");
        assert_eq!(params["collaborationMode"]["settings"]["model"], "gpt-5");
        assert_eq!(
            params["collaborationMode"]["settings"]["reasoning_effort"],
            "high"
        );
    }
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn first_message_uses_the_selected_models_fallback_with_native_permissions() {
    let h = harness("complete").await;
    let input: DraftInput = serde_json::from_value(serde_json::json!({
        "text": "first",
        "attachments": [],
        "options": { "model": "gpt-5.2", "thinking": "medium" }
    }))
    .unwrap();
    let first = h
        .runtime
        .start_thread(&ConversationTarget::project(h.project_id), input)
        .await
        .unwrap();
    assert_eq!(first.effective_reasoning_effort.as_deref(), Some("medium"));
    let start = &requests(&h.log_path, "thread/start")[0]["params"];
    let turn = &requests(&h.log_path, "turn/start")[0]["params"];
    assert_eq!(start["config"]["model_reasoning_effort"], "medium");
    assert_eq!(turn["effort"], "medium");
    for params in [start, turn] {
        assert_eq!(params["model"], "gpt-5.2");
        assert!(params.get("approvalPolicy").is_none());
    }
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn codex_defaults_do_not_inject_overrides_on_start_turn_or_resume() {
    let h = harness("complete").await;
    let input: DraftInput = serde_json::from_value(serde_json::json!({
        "text": "use config", "attachments": []
    }))
    .unwrap();
    let first = h
        .runtime
        .start_thread(&ConversationTarget::project(h.project_id), input)
        .await
        .unwrap();
    assert_eq!(first.options.approval_preset, ApprovalPreset::CodexDefault);
    assert_eq!(first.codex_approval_preset, Some(ApprovalPreset::ReadOnly));
    let id = &first.thread_id;
    wait_snapshot(&h.runtime, id, "first turn", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    h.runtime.close_thread(id).await.unwrap();
    let reopened = h.runtime.open_thread(id).await.unwrap();
    assert_eq!(reopened.options, first.options);
    assert_eq!(reopened.codex_approval_preset, first.codex_approval_preset);
    h.runtime.send(id, "more", &[]).await.unwrap();
    for (method, count) in [("thread/start", 1), ("turn/start", 2), ("thread/resume", 1)] {
        let calls = requests(&h.log_path, method);
        assert_eq!(calls.len(), count);
        for call in calls {
            for key in [
                "model",
                "config",
                "effort",
                "approvalPolicy",
                "approvalsReviewer",
                "sandbox",
                "sandboxPolicy",
            ] {
                assert!(call["params"].get(key).is_none(), "{method} overrode {key}");
            }
        }
    }
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn only_an_explicit_approval_selection_overrides_the_app_default() {
    let harness = harness("complete").await;
    harness
        .store
        .update_settings(&SettingsUpdate {
            default_approval_preset: Some(ApprovalPreset::WorkspaceWrite),
            ..Default::default()
        })
        .unwrap();
    for (preset, expected) in [
        (Some(ApprovalPreset::ReadOnly), "readOnly"),
        (None, "workspaceWrite"),
    ] {
        let options = DraftOptions {
            thinking: Some("high".into()),
            approval_preset: preset.map(DraftApproval::Preset),
            ..Default::default()
        };
        let snapshot = harness
            .runtime
            .start_thread(
                &ConversationTarget::project(harness.project_id),
                DraftInput {
                    options,
                    ..message("hello")
                },
            )
            .await
            .unwrap();
        assert_eq!(
            snapshot.options.approval_preset,
            preset.unwrap_or(ApprovalPreset::WorkspaceWrite)
        );
        wait_snapshot(&harness.runtime, &snapshot.thread_id, "first turn", |s| {
            s.status == ThreadLifecycleStatus::Idle
        })
        .await;
        let turns = requests(&harness.log_path, "turn/start");
        let policy = &turns.last().unwrap()["params"]["sandboxPolicy"];
        assert_eq!(policy["type"], expected);
    }
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn plan_mode_is_rejected_when_codex_does_not_advertise_it() {
    let harness = harness("no_plan").await;
    let options = DraftOptions {
        plan_mode: true,
        ..Default::default()
    };
    let error = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            DraftInput {
                options,
                ..message("plan")
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::INVALID_REQUEST);
    assert!(requests(&harness.log_path, "thread/start").is_empty());
    assert!(requests(&harness.log_path, "turn/start").is_empty());
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("hello"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "initial turn to finish",
        |snapshot| snapshot.status == ThreadLifecycleStatus::Idle,
    )
    .await;
    let error = harness
        .runtime
        .set_options(
            &thread_id,
            ThreadOptions {
                plan_mode: true,
                ..ThreadOptions::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::INVALID_REQUEST);
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn process_crash_marks_thread_error_and_notifies() {
    let harness = harness("crash").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("boom"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    let failed = wait_snapshot(&harness.runtime, &thread_id, "crash status", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Error
    })
    .await;
    assert_eq!(failed.status, ThreadLifecycleStatus::Error);
    assert!(
        harness
            .sink
            .app_notifications()
            .iter()
            .any(|notification| notification.kind == NotificationKind::TurnFailed)
    );
    let status_error = harness
        .sink
        .events()
        .into_iter()
        .find_map(|event| match event {
            CoreEvent::Thread { event, .. } => match *event {
                ThreadEvent::StatusChanged { error, .. } => error,
                _ => None,
            },
            _ => None,
        });
    assert!(
        status_error
            .as_deref()
            .unwrap_or_default()
            .contains("fake app-server crashed")
    );
    harness.runtime.close_thread(&thread_id).await.unwrap();
    let reopened = harness.runtime.open_thread(&thread_id).await.unwrap();
    assert_eq!(reopened.status, ThreadLifecycleStatus::Interrupted);
    assert!(reopened.last_interrupted);
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn resync_replaces_timeline_and_advances_seq() {
    let harness = harness("complete").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("sync me"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    let before = wait_snapshot(&harness.runtime, &thread_id, "idle", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
    })
    .await;
    let after = harness.runtime.resync_thread(&thread_id).await.unwrap();
    assert!(after.seq > before.seq);
    assert!(
        assistant_texts(&after)
            .iter()
            .any(|text| text.contains("Echo: sync me"))
    );
    let snapshots = harness
        .sink
        .events()
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                CoreEvent::Thread {
                    thread_id: id,
                    event,
                    ..
                } if id == &thread_id
                    && matches!(event.as_ref(), ThreadEvent::Snapshot { .. })
            )
        })
        .count();
    assert!(snapshots >= 2);
    harness.runtime.close_all().await.unwrap();
}

fn finish_turn_without_notification(harness: &Harness, thread_id: &str) {
    let state_path = thread_state_path(&harness.state_dir, thread_id);
    let mut state: Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    state["status"] = serde_json::json!({ "type": "idle" });
    state["turns"].as_array_mut().unwrap().last_mut().unwrap()["status"] =
        Value::String("completed".to_string());
    std::fs::write(&state_path, serde_json::to_string(&state).unwrap()).unwrap();
}

#[tokio::test]
async fn recovery_snapshot_clears_the_pending_count_without_a_separate_delta() {
    let harness = harness("approval").await;
    let started = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("first"),
        )
        .await
        .unwrap();
    let id = &started.thread_id;
    wait_snapshot(&harness.runtime, id, "approval", |snapshot| {
        !snapshot.pending_requests.is_empty()
    })
    .await;
    finish_turn_without_notification(&harness, id);
    harness.runtime.resync_thread(id).await.unwrap();
    let counts: Vec<_> = harness
        .sink
        .events()
        .iter()
        .filter_map(|event| match event {
            CoreEvent::Thread {
                thread_id, event, ..
            } if thread_id == id => event.pending_count(),
            _ => None,
        })
        .collect();
    assert!(
        counts.ends_with(&[1, 0]),
        "unexpected pending counts: {counts:?}"
    );
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn resync_recovers_lost_turn_completion_and_drains_queue() {
    let harness = harness("hold_first").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("first"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "active first turn",
        |snapshot| snapshot.active_turn_id.is_some(),
    )
    .await;
    let queued = harness
        .runtime
        .send(&thread_id, "queued after lost completion", &[])
        .await
        .unwrap();
    assert!(matches!(queued, SendOutcome::Queued { .. }));

    // Simulate Codex finishing the turn while the completion notification was lost on the
    // transport. The authoritative read must clear the stale active turn and resume the queue.
    finish_turn_without_notification(&harness, &thread_id);

    let synced = harness.runtime.resync_thread(&thread_id).await.unwrap();
    assert_eq!(synced.status, ThreadLifecycleStatus::Idle);
    assert!(synced.active_turn_id.is_none());
    assert!(!synced.last_interrupted);

    // The reply can finish streaming before turn/completed makes the thread idle.
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "queued turn completed after authoritative resync",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::Idle
                && snapshot.queue.is_empty()
                && assistant_texts(snapshot)
                    .iter()
                    .any(|text| text.contains("queued after lost completion"))
        },
    )
    .await;
    assert_eq!(requests(&harness.log_path, "turn/start").len(), 2);
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn close_all_emits_interrupted_snapshot_for_running_threads() {
    let harness = harness("hold_first").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("interrupt on close"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(&harness.runtime, &thread_id, "active turn", |snapshot| {
        snapshot.active_turn_id.is_some()
    })
    .await;

    harness.runtime.close_all().await.unwrap();

    assert!(harness.runtime.snapshot(&thread_id).await.is_none());
    assert!(harness.sink.events().into_iter().any(|event| matches!(
        event,
        CoreEvent::Thread { thread_id: id, event, .. }
            if id == thread_id
                && matches!(
                    event.as_ref(),
                    ThreadEvent::Snapshot { snapshot }
                        if snapshot.status == ThreadLifecycleStatus::Interrupted
                            && snapshot.active_turn_id.is_none()
                            && snapshot.last_interrupted
                            && snapshot.pending_requests.is_empty()
                )
    )));
}

#[tokio::test]
async fn close_thread_cancels_inflight_open() {
    let harness = harness("slow_open").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("slow reopen"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "initial turn idle",
        |snapshot| snapshot.status == ThreadLifecycleStatus::Idle,
    )
    .await;
    harness.runtime.close_thread(&thread_id).await.unwrap();

    let open_runtime = harness.runtime.clone();
    let open_thread_id = thread_id.clone();
    let open_task = tokio::spawn(async move { open_runtime.open_thread(&open_thread_id).await });
    wait_for_requests(&harness.log_path, "thread/resume", 1).await;

    let close_started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(2),
        harness.runtime.close_thread(&thread_id),
    )
    .await
    .expect("close_thread should cancel an in-flight open")
    .unwrap();
    assert!(close_started.elapsed() < Duration::from_secs(2));

    let open_result = tokio::time::timeout(Duration::from_secs(2), open_task)
        .await
        .expect("cancelled open should finish promptly")
        .unwrap();
    assert_eq!(open_result.unwrap_err().code, codes::THREAD_NOT_READY);
    assert!(harness.runtime.snapshot(&thread_id).await.is_none());
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn close_all_cancels_inflight_open() {
    let harness = harness("slow_open").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("slow shutdown"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "initial turn idle",
        |snapshot| snapshot.status == ThreadLifecycleStatus::Idle,
    )
    .await;
    harness.runtime.close_thread(&thread_id).await.unwrap();

    let open_runtime = harness.runtime.clone();
    let open_thread_id = thread_id.clone();
    let open_task = tokio::spawn(async move { open_runtime.open_thread(&open_thread_id).await });
    wait_for_requests(&harness.log_path, "thread/resume", 1).await;

    tokio::time::timeout(Duration::from_secs(2), harness.runtime.close_all())
        .await
        .expect("close_all should cancel an in-flight open")
        .unwrap();
    let open_result = tokio::time::timeout(Duration::from_secs(2), open_task)
        .await
        .expect("cancelled open should finish promptly")
        .unwrap();
    assert_eq!(open_result.unwrap_err().code, codes::THREAD_NOT_READY);
    assert!(harness.runtime.snapshot(&thread_id).await.is_none());
}

#[tokio::test]
async fn subagent_history_is_read_only_and_nested_children_open() {
    let harness = harness("complete").await;
    let root = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("root"),
        )
        .await
        .unwrap();
    wait_snapshot(&harness.runtime, &root.thread_id, "root idle", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
    })
    .await;

    let self_error = harness
        .runtime
        .open_subagent(&root.thread_id, &root.thread_id)
        .await
        .unwrap_err();
    assert_eq!(self_error.code, codes::INVALID_REQUEST);

    let root_path = thread_state_path(&harness.state_dir, &root.thread_id);
    let root_state: Value =
        serde_json::from_str(&std::fs::read_to_string(&root_path).unwrap()).unwrap();
    let mut child_state = root_state.clone();
    child_state["id"] = Value::String("thread-child".to_string());
    child_state["sessionId"] = Value::String("thread-child".to_string());
    child_state["parentThreadId"] = Value::String(root.thread_id.clone());
    child_state["name"] = Value::String("Child agent".to_string());
    std::fs::write(
        thread_state_path(&harness.state_dir, "thread-child"),
        serde_json::to_string_pretty(&child_state).unwrap(),
    )
    .unwrap();

    let mut foreign_state = root_state;
    foreign_state["id"] = Value::String("thread-foreign".to_string());
    foreign_state["sessionId"] = Value::String("thread-foreign".to_string());
    foreign_state["parentThreadId"] = Value::Null;
    std::fs::write(
        thread_state_path(&harness.state_dir, "thread-foreign"),
        serde_json::to_string_pretty(&foreign_state).unwrap(),
    )
    .unwrap();
    let foreign_error = harness
        .runtime
        .open_subagent(&root.thread_id, "thread-foreign")
        .await
        .unwrap_err();
    assert_eq!(foreign_error.code, codes::INVALID_REQUEST);

    let child = harness
        .runtime
        .open_subagent(&root.thread_id, "thread-child")
        .await
        .unwrap();
    assert!(child.read_only);
    assert_eq!(
        child.parent_thread_id.as_deref(),
        Some(root.thread_id.as_str())
    );
    assert!(!child.items.is_empty());
    let error = harness
        .runtime
        .send("thread-child", "no input", &[])
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::THREAD_READ_ONLY);
    let wrong_parent = harness
        .runtime
        .open_subagent("some-other-parent", "thread-child")
        .await
        .unwrap_err();
    assert_eq!(wrong_parent.code, codes::INVALID_REQUEST);

    let mut grandchild_state = child_state.clone();
    grandchild_state["id"] = Value::String("thread-grandchild".to_string());
    grandchild_state["sessionId"] = Value::String("thread-grandchild".to_string());
    grandchild_state["parentThreadId"] = Value::String("thread-child".to_string());
    grandchild_state["name"] = Value::String("Grandchild".to_string());
    std::fs::write(
        thread_state_path(&harness.state_dir, "thread-grandchild"),
        serde_json::to_string_pretty(&grandchild_state).unwrap(),
    )
    .unwrap();
    let grandchild = harness
        .runtime
        .open_subagent("thread-child", "thread-grandchild")
        .await
        .unwrap();
    assert!(grandchild.read_only);
    assert_eq!(grandchild.parent_thread_id.as_deref(), Some("thread-child"));

    harness.runtime.close_thread(&root.thread_id).await.unwrap();
    assert!(harness.runtime.snapshot("thread-child").await.is_none());
    assert!(
        harness
            .runtime
            .snapshot("thread-grandchild")
            .await
            .is_none()
    );
    harness.runtime.close_all().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn redirected_cwd_blocks_start_resume_and_unarchive_retry_before_rpc() {
    use std::fs;

    for (start, pause, expected_resumes) in [
        (true, "initialize", 0),
        (false, "initialize", 0),
        (false, "thread/unarchive", 0),
    ] {
        let h = harness("paused_cwd").await;
        let target = ConversationTarget::project(h.project_id);
        let existing = if start {
            None
        } else {
            let snapshot = h
                .runtime
                .start_thread(&target, message("seed"))
                .await
                .unwrap();
            wait_snapshot(&h.runtime, &snapshot.thread_id, "idle", |s| {
                s.status == ThreadLifecycleStatus::Idle
            })
            .await;
            h.runtime.close_thread(&snapshot.thread_id).await.unwrap();
            Some(snapshot.thread_id)
        };
        if pause == "thread/unarchive" {
            let id = existing.as_deref().unwrap();
            let path = thread_state_path(&h.state_dir, id);
            let mut thread: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            thread["archived"] = true.into();
            fs::write(path, thread.to_string()).unwrap();
            h.store.set_session_archived(id, None).unwrap();
        }
        fs::write(h.state_dir.join("pause"), pause).unwrap();
        let operation = async {
            match &existing {
                Some(id) => h.runtime.open_thread(id).await,
                None => h.runtime.start_thread(&target, message("blocked")).await,
            }
        };
        let redirect = async {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !h.state_dir.join("paused").exists() {
                assert!(Instant::now() < deadline, "did not pause at {pause}");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let path = h._dir.path().join("project");
            let other = h._dir.path().join("other");
            fs::create_dir(&other).unwrap();
            fs::rename(&path, h._dir.path().join("original")).unwrap();
            std::os::unix::fs::symlink(other, path).unwrap();
            fs::write(h.state_dir.join("release"), "").unwrap();
        };
        let (result, ()) = tokio::join!(operation, redirect);
        assert_eq!(result.unwrap_err().code, codes::PROJECT_PATH_INVALID);
        assert_eq!(
            requests(&h.log_path, "thread/start").len(),
            usize::from(!start)
        );
        assert_eq!(
            requests(&h.log_path, "thread/resume").len(),
            expected_resumes
        );
        assert_eq!(
            requests(&h.log_path, "thread/unarchive").len(),
            usize::from(pause == "thread/unarchive")
        );
        h.runtime.close_all().await.unwrap();
    }
}

#[tokio::test]
async fn codex_archive_before_or_during_resume_never_triggers_an_implicit_restore() {
    for scenario in ["complete", "archive_on_resume"] {
        let harness = harness(scenario).await;
        let snapshot = harness
            .runtime
            .start_thread(
                &ConversationTarget::project(harness.project_id),
                message("archive me"),
            )
            .await
            .unwrap();
        let thread_id = snapshot.thread_id.clone();
        wait_snapshot(&harness.runtime, &thread_id, "idle", |snapshot| {
            snapshot.status == ThreadLifecycleStatus::Idle
        })
        .await;
        harness.runtime.close_thread(&thread_id).await.unwrap();

        let state_path = thread_state_path(&harness.state_dir, &thread_id);
        let mut state: Value =
            serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
        state["archived"] = Value::Bool(scenario == "complete");
        std::fs::write(&state_path, serde_json::to_string(&state).unwrap()).unwrap();

        let error = harness.runtime.open_thread(&thread_id).await.unwrap_err();
        assert_eq!(error.code, codes::THREAD_NOT_READY);
        let local = harness.store.visible_session(&thread_id).unwrap();
        assert!(local.is_archived() && !local.codex_archive_pending);
        assert!(requests(&harness.log_path, "thread/unarchive").is_empty());
        assert_eq!(
            requests(&harness.log_path, "thread/resume").len(),
            usize::from(scenario == "archive_on_resume")
        );
        harness.runtime.close_all().await.unwrap();
    }
}

#[tokio::test]
async fn catalog_adapter_uses_short_lived_codex_processes() {
    let harness = harness("complete").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("catalog me"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(&harness.runtime, &thread_id, "idle", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
    })
    .await;
    harness.runtime.close_all().await.unwrap();

    let engine = harness.runtime.engine();
    let metadata = engine
        .list_thread_metadata(std::slice::from_ref(&thread_id))
        .await
        .unwrap();
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].id, thread_id);
    assert_eq!(metadata[0].preview, "catalog me");

    let models = engine.list_models().await.unwrap();
    assert_eq!(models.len(), 2);
    assert!(
        models
            .iter()
            .any(|model| model.is_default && model.model == "gpt-5")
    );

    let modes = engine.list_collaboration_modes().await.unwrap();
    assert!(
        modes
            .iter()
            .any(|mode| mode.mode.as_deref() == Some("plan"))
    );

    let primary = harness
        .store
        .get_project(harness.project_id)
        .unwrap()
        .primary_folder()
        .unwrap()
        .path
        .clone();
    std::fs::write(std::path::Path::new(&primary).join("README.md"), "notes").unwrap();
    let files = engine
        .fuzzy_file_search(&primary, std::slice::from_ref(&primary), "read")
        .await
        .unwrap();
    assert!(files.iter().any(|file| {
        file.file_name == "README.md"
            && file.path == "README.md"
            && file.root == primary
            && file.absolute_path
                == std::path::Path::new(&primary)
                    .join("README.md")
                    .to_str()
                    .unwrap()
    }));

    engine.rename_thread(&thread_id, "Renamed").await.unwrap();
    let metadata = engine
        .list_thread_metadata(std::slice::from_ref(&thread_id))
        .await
        .unwrap();
    assert_eq!(metadata[0].title.as_deref(), Some("Renamed"));

    engine.archive_thread(&thread_id).await.unwrap();
    let archived = engine
        .list_thread_metadata(std::slice::from_ref(&thread_id))
        .await
        .unwrap();
    assert_eq!(archived[0].archived, Some(true));

    engine.delete_thread(&thread_id).await.unwrap();
    let missing = engine.list_thread_metadata(&[thread_id]).await.unwrap();
    assert!(missing.is_empty());
}

#[tokio::test]
async fn file_changes_stream_and_finalize_with_inline_diff() {
    let harness = harness("file_patch").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("change a file"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    let finished = wait_snapshot(
        &harness.runtime,
        &thread_id,
        "completed file change",
        |snapshot| {
            snapshot.status == ThreadLifecycleStatus::Idle
                && snapshot.items.iter().any(|item| {
                    matches!(
                        &item.kind,
                        TimelineItemKind::FileChange { files, status }
                            if status == "completed"
                                && files.len() == 1
                                && files[0].path == "src/main.rs"
                                && files[0].kind == "update"
                                && files[0].diff.contains("+new")
                    )
                })
        },
    )
    .await;
    assert!(
        assistant_texts(&finished)
            .iter()
            .any(|text| text.contains("Patched"))
    );
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn closing_pending_thread_emits_empty_pending_requests() {
    let harness = harness("approval").await;
    let snapshot = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            message("needs approval"),
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_snapshot(
        &harness.runtime,
        &thread_id,
        "pending approval before close",
        |snapshot| !snapshot.pending_requests.is_empty(),
    )
    .await;

    harness.runtime.close_thread(&thread_id).await.unwrap();

    assert!(harness.sink.events().into_iter().any(|event| matches!(
        event,
        CoreEvent::Thread { thread_id: id, event, .. }
            if id == thread_id
                && matches!(
                    event.as_ref(),
                    ThreadEvent::PendingRequestsChanged { pending_requests }
                        if pending_requests.is_empty()
                )
    )));
    assert!(harness.runtime.snapshot(&thread_id).await.is_none());
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn failed_first_turn_rolls_back_session_and_preserves_draft() {
    let harness = harness("turn_start_error").await;
    let options = DraftOptions {
        model: Some("gpt-5".into()),
        ..Default::default()
    };
    harness
        .store
        .save_draft(
            &ConversationTarget::project(harness.project_id),
            DraftInput {
                options: options.clone(),
                ..message("keep this draft")
            },
            now_ms(),
        )
        .unwrap();

    let error = harness
        .runtime
        .start_thread(
            &ConversationTarget::project(harness.project_id),
            DraftInput {
                options: options.clone(),
                ..message("keep this draft")
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::CODEX_PROTOCOL_ERROR);
    assert!(
        harness
            .store
            .list_sessions(
                Some(SessionScope::Project {
                    project_id: harness.project_id
                }),
                true
            )
            .unwrap()
            .is_empty()
    );
    let draft = harness
        .store
        .get_draft(&ConversationTarget::project(harness.project_id))
        .unwrap()
        .unwrap();
    assert_eq!(draft.input.text, "keep this draft");
    assert_eq!(draft.input.options, options);
    assert_eq!(requests(&harness.log_path, "thread/delete").len(), 1);
    assert!(harness.runtime.running_thread_ids().await.is_empty());
    harness.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn rename_rejects_non_relay_threads() {
    let harness = harness("complete").await;
    let error = harness
        .runtime
        .rename("foreign-thread", "Should not work")
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::SESSION_NOT_FOUND);
    assert!(requests(&harness.log_path, "thread/name/set").is_empty());
}

#[allow(dead_code)]
fn assert_core_error_code(error: CoreError, code: &str) {
    assert_eq!(error.code, code);
}

#[tokio::test]
async fn independent_resume_send_and_whole_thread_fork_share_the_registered_directory() {
    use relay_lib::core::model::{DirectorySource, Session};
    let h = harness("complete").await;
    let path = h._dir.path().join("independent");
    std::fs::create_dir(&path).unwrap();
    let directory = h
        .store
        .register_directory(path.to_str().unwrap(), DirectorySource::Relay)
        .unwrap();
    let location = h.store.directory_location(directory.id).unwrap();
    let source = Session::new("solo".into(), &location, ThreadOptions::default(), 1);
    h.store.insert_session(&source).unwrap();
    std::fs::write(
        h.state_dir.join("solo.json"),
        serde_json::json!({
            "id": "solo", "sessionId": "solo", "cwd": directory.path, "preview": "",
            "model": "gpt-5", "createdAt": 1, "updatedAt": 1, "turnCounter": 0, "turns": [],
            "archived": false, "status": {"type": "idle"}, "indexed": true
        })
        .to_string(),
    )
    .unwrap();
    let opened = h.runtime.open_thread("solo").await.unwrap();
    assert_eq!(opened.project_id, None);
    assert_eq!(opened.directory_id, Some(directory.id));
    let target = ConversationTarget::session("solo");
    let draft = h.store.save_draft(&target, message("hello"), 1).unwrap();
    h.runtime
        .submit_draft("solo", draft.revision, DeliveryIntent::Send)
        .await
        .unwrap();
    assert!(h.store.get_draft(&target).unwrap().is_none());
    wait_snapshot(&h.runtime, "solo", "independent turn", |snapshot| {
        snapshot.status == ThreadLifecycleStatus::Idle
            && assistant_texts(snapshot)
                .iter()
                .any(|s| s.contains("Echo: hello"))
    })
    .await;
    let fork = h.runtime.fork("solo").await.unwrap();
    assert_eq!(fork.project_id, None);
    assert_eq!(fork.directory_id, opened.directory_id);
    assert_eq!(
        h.store
            .visible_session(&fork.thread_id)
            .unwrap()
            .forked_from
            .as_deref(),
        Some("solo")
    );
    for method in ["thread/resume", "thread/fork", "turn/start"] {
        let calls = requests(&h.log_path, method);
        assert!(!calls.is_empty());
        assert!(
            calls
                .iter()
                .all(|call| call["params"]["cwd"] == directory.path)
        );
    }
    assert!(h.sink.events().iter().any(|event| matches!(
        event,
        CoreEvent::SessionsChanged {
            scope: SessionScope::Independent
        }
    )));
    h.runtime.close_all().await.unwrap();
    h.store.delete_session("solo").unwrap();
    assert_eq!(h.store.get_directory(directory.id).unwrap(), directory);
    assert_eq!(
        h.store
            .resolve_target(&ConversationTarget::session(&fork.thread_id))
            .unwrap(),
        Some(location)
    );
    assert!(path.is_dir());
}

#[tokio::test]
async fn independent_delayed_thread_start_preserves_a_newer_draft_and_shutdown_receipt() {
    for shutdown in [false, true] {
        let h = harness("delayed_start").await;
        let target = ConversationTarget::NewIndependent;
        let root = h._dir.path().join("solo");
        std::fs::create_dir(&root).unwrap();
        h.store
            .update_settings(&SettingsUpdate {
                independent_root: Some(root.to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        let input = DraftInput {
            submission_id: Some(uuid::Uuid::new_v4()),
            ..message("first")
        };
        let saved = h.store.save_draft(&target, input.clone(), 1).unwrap();
        let runtime = h.runtime.clone();
        let first = input.clone();
        let pending = tokio::spawn(async move {
            runtime
                .start_thread(&ConversationTarget::NewIndependent, first)
                .await
        });
        wait_for_requests(&h.log_path, "thread/start", 1).await;
        if shutdown {
            h.runtime.close_all().await.unwrap();
        } else {
            h.store.hold_draft(&target, saved.revision).unwrap();
            h.store.save_draft(&target, message("next"), 2).unwrap();
        }
        std::fs::write(h.state_dir.join("release-start"), "").unwrap();
        let result = pending.await.unwrap();
        if shutdown {
            assert!(result.is_err());
            assert!(requests(&h.log_path, "turn/start").is_empty());
            assert!(requests(&h.log_path, "thread/delete").is_empty());
            let restored = h.runtime.start_thread(&target, input).await.unwrap();
            assert!(restored.directory_id.is_some());
        } else {
            result.unwrap();
            assert!(h.store.held_drafts(&target).unwrap().is_empty());
            assert_eq!(
                h.store.get_draft(&target).unwrap().unwrap().input,
                message("next")
            );
        }
        assert_eq!(requests(&h.log_path, "thread/start").len(), 1);
        assert_eq!(requests(&h.log_path, "turn/start").len(), 1);
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
        h.runtime.close_all().await.unwrap();
    }
}

#[tokio::test]
async fn submitted_revisions_are_checked_before_queue_and_steer() {
    let h = harness("hold_first").await;
    let first = h
        .runtime
        .start_thread(&ConversationTarget::project(h.project_id), message("first"))
        .await
        .unwrap();
    let id = &first.thread_id;
    let target = ConversationTarget::session(id);
    let save = |text| {
        h.store
            .save_draft(&target, message(text), now_ms())
            .unwrap()
    };
    let stale = save("same text");
    let next = save("same text");
    assert!(
        h.runtime
            .submit_draft(id, stale.revision, DeliveryIntent::Send)
            .await
            .is_err()
    );
    assert!(h.store.list_queue(id).unwrap().is_empty());
    let wrong_turn = DeliveryIntent::Queue {
        expected_turn_id: "old".into(),
    };
    assert!(
        h.runtime
            .submit_draft(id, next.revision, wrong_turn)
            .await
            .is_err()
    );
    assert_eq!(h.store.get_draft(&target).unwrap().unwrap(), next);
    let queue = DeliveryIntent::Queue {
        expected_turn_id: "turn-1".into(),
    };
    h.runtime
        .submit_draft(id, next.revision, queue)
        .await
        .unwrap();
    assert!(h.store.get_draft(&target).unwrap().is_none());
    assert!(
        h.runtime
            .submit_draft(id, next.revision, DeliveryIntent::Send)
            .await
            .is_err()
    );

    let auto = save("also queued");
    h.runtime
        .submit_draft(id, auto.revision, DeliveryIntent::Send)
        .await
        .unwrap();
    assert!(h.store.get_draft(&target).unwrap().is_none());
    let steer = save("adjust");
    let intent = DeliveryIntent::Steer {
        expected_turn_id: "turn-1".into(),
    };
    assert_eq!(
        h.runtime
            .submit_draft(id, steer.revision, intent)
            .await
            .unwrap(),
        SendOutcome::Steered
    );
    assert!(h.store.get_draft(&target).unwrap().is_none());
    assert_eq!(requests(&h.log_path, "turn/steer").len(), 1);
    let editing = save("after steer");
    h.runtime.close_thread(id).await.unwrap();
    let reopened = h.runtime.open_thread(id).await.unwrap();
    assert_eq!(
        reopened
            .queue
            .iter()
            .map(|q| q.text.as_str())
            .collect::<Vec<_>>(),
        ["same text", "also queued"]
    );
    assert_eq!(h.store.get_draft(&target).unwrap(), Some(editing));
    assert_eq!(requests(&h.log_path, "turn/start").len(), 1);
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn late_turn_ack_keeps_the_newer_session_draft_and_missing_images_are_recoverable() {
    let h = harness("pending_first_ack").await;
    let release = h.state_dir.join("release-ack");
    std::fs::write(&release, "").unwrap();
    let first = h
        .runtime
        .start_thread(&ConversationTarget::project(h.project_id), message("first"))
        .await
        .unwrap();
    let id = first.thread_id;
    wait_snapshot(&h.runtime, &id, "idle first turn", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    std::fs::remove_file(&release).unwrap();
    let target = ConversationTarget::session(&id);
    let invalid = h
        .store
        .save_draft(
            &target,
            DraftInput {
                attachments: vec![Attachment {
                    id: "gone".into(),
                    path: h.state_dir.join("gone.png").display().to_string(),
                    ..Default::default()
                }],
                ..message("keep text")
            },
            1,
        )
        .unwrap();
    assert_eq!(
        h.runtime
            .submit_draft(&id, invalid.revision, DeliveryIntent::Send)
            .await
            .unwrap_err()
            .code,
        codes::ATTACHMENT_INVALID
    );
    assert_eq!(h.store.get_draft(&target).unwrap(), Some(invalid));
    let sent = h
        .store
        .save_draft(&target, message("keep text"), 2)
        .unwrap();
    let runtime = h.runtime.clone();
    let thread_id = id.clone();
    let sending = tokio::spawn(async move {
        runtime
            .submit_draft(&thread_id, sent.revision, DeliveryIntent::Send)
            .await
    });
    wait_for_requests(&h.log_path, "turn/start", 2).await;
    h.store.hold_draft(&target, sent.revision).unwrap();
    let newer = h
        .store
        .save_draft(&target, message("still typing"), 3)
        .unwrap();
    std::fs::write(&release, "").unwrap();
    sending.await.unwrap().unwrap();
    // A late hold request cannot bring an accepted message back.
    h.store.hold_draft(&target, sent.revision).unwrap();
    assert!(h.store.held_drafts(&target).unwrap().is_empty());
    assert_eq!(h.store.get_draft(&target).unwrap(), Some(newer));
    h.runtime.close_all().await.unwrap();
}

#[tokio::test]
async fn pausing_an_automatic_goal_keeps_its_last_intermediate_reply_quiet() {
    let h = harness("automatic_goal_pause").await;
    let rt = &h.runtime;
    let id = rt
        .start_thread(&ConversationTarget::project(h.project_id), message("seed"))
        .await
        .unwrap()
        .thread_id;
    wait_snapshot(rt, &id, "seed", |s| s.status == ThreadLifecycleStatus::Idle).await;
    rt.set_goal(&id, "Proceed").await.unwrap();
    wait_snapshot(rt, &id, "goal turn", |s| {
        s.active_turn_id.as_deref() == Some("auto")
    })
    .await;
    rt.set_goal_paused(&id, true).await.unwrap();
    wait_snapshot(rt, &id, "goal paused", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    assert_eq!(h.sink.app_notifications().len(), 1);
    rt.send(&id, "ordinary turn", &[]).await.unwrap();
    wait_snapshot(rt, &id, "user turn", |s| {
        s.status == ThreadLifecycleStatus::Idle
    })
    .await;
    assert_eq!(h.sink.app_notifications().len(), 2);
}
