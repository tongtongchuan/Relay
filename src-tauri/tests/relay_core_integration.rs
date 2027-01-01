mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::message;
use relay_lib::codex::{CodexLaunch, ProcessCodexEngine};
use relay_lib::core::errors::codes;
use relay_lib::core::events::{CoreEvent, ThreadEvent};
use relay_lib::core::model::{
    ApprovalPreset, CodexProbe, ConversationTarget, DraftApproval, DraftInput, DraftOptions,
    Project, ProjectAddResult, ProjectFolderEdit, ProjectSettingsUpdate, QueuePause, ReceiptAction,
    ReceiptOutcome, SendOutcome, SessionScope, ThreadLifecycleStatus, ThreadOptions,
    TimelineItemKind,
};
use relay_lib::core::{RelayCore, RelayCoreConfig};
use relay_lib::shell::events::{BridgeUpdate, EventBridge};
use tempfile::TempDir;
use tokio::sync::broadcast;

struct Harness {
    _dir: TempDir,
    core: Arc<RelayCore>,
}

impl Harness {
    fn messages(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self._dir.path().join("fake-codex.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter_map(|entry| entry.get("message").cloned())
            .collect()
    }

    fn request_messages(&self, method: &str) -> Vec<serde_json::Value> {
        self.messages()
            .into_iter()
            .filter(|message| {
                message.get("method").and_then(serde_json::Value::as_str) == Some(method)
                    && message.get("id").is_some()
            })
            .collect()
    }

    fn requests_for_thread(&self, method: &str, thread_id: &str) -> Vec<serde_json::Value> {
        self.request_messages(method)
            .into_iter()
            .filter(|message| {
                message["params"]
                    .get("threadId")
                    .and_then(serde_json::Value::as_str)
                    == Some(thread_id)
            })
            .collect()
    }

    fn last_turn_start(&self) -> serde_json::Value {
        let log = std::fs::read_to_string(self._dir.path().join("fake-codex.jsonl")).unwrap();
        let last_start = log
            .lines()
            .rev()
            .find(|line| line.contains("\"turn/start\""))
            .unwrap();
        serde_json::from_str(last_start).unwrap()
    }

    fn add_child(&self, id: &str) {
        let state = self._dir.path().join("state");
        let mut child: serde_json::Value =
            serde_json::from_slice(&std::fs::read(state.join(format!("{id}.json"))).unwrap())
                .unwrap();
        child["id"] = "thread-child".into();
        child["sessionId"] = "thread-child".into();
        child["parentThreadId"] = id.into();
        std::fs::write(state.join("thread-child.json"), child.to_string()).unwrap();
    }
}

// Poll once, leaving the operation suspended at its first await.
async fn assert_pending<T: std::fmt::Debug>(operation: impl Future<Output = T>) {
    tokio::select! {
        biased;
        result = operation => panic!("unexpected early result {result:?}"),
        _ = std::future::ready(()) => {}
    }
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

async fn harness(scenario: &str) -> (Harness, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("project");
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&project_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    let core = open_core(&dir, scenario);
    (Harness { _dir: dir, core }, project_dir)
}

fn open_core(dir: &TempDir, scenario: &str) -> Arc<RelayCore> {
    let state_dir = dir.path().join("state");
    let log_path = dir.path().join("fake-codex.jsonl");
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
    let config = RelayCoreConfig {
        database_path: dir.path().join("relay.sqlite"),
        codex_custom_path: None,
        stderr_log_path: None,
    };
    Arc::new(RelayCore::open_with_engine(config, engine).unwrap())
}

async fn add_project(core: &RelayCore, path: &Path) -> Project {
    let ProjectAddResult::Added { project } = core
        .add_project(path.to_str().unwrap(), None)
        .await
        .unwrap()
    else {
        panic!("unexpected restore choice")
    };
    project
}

async fn wait_for_rpc(harness: &Harness, method: &str) {
    let log = harness._dir.path().join("fake-codex.jsonl");
    let method = format!("\"{method}\"");
    tokio::time::timeout(Duration::from_secs(4), async {
        while !std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains(&method)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("fixture did not receive {method}"));
}

async fn wait_for_status(
    rx: &mut broadcast::Receiver<CoreEvent>,
    thread_id: &str,
    expected: ThreadLifecycleStatus,
) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let event = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("timed out waiting for thread status")
            .expect("event channel closed");
        if let CoreEvent::Thread {
            thread_id: event_thread,
            event,
            ..
        } = event
            && event_thread == thread_id
            && let ThreadEvent::StatusChanged { status, .. } = event.as_ref()
            && *status == expected
        {
            return;
        }
    }
}

#[tokio::test]
async fn composer_inspections_use_workspace_skills_and_live_usage_without_chat_messages() {
    use relay_lib::codex::inspection::Inspection;
    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let target = ConversationTarget::project(project.id);
    let skills =
        serde_json::to_value(h.core.inspect(&target, Inspection::Skills).await.unwrap()).unwrap();
    assert_eq!(
        skills["skills"],
        serde_json::json!([{"name":"write-docs","description":"Write docs"}])
    );
    assert!(h.request_messages("turn/start").is_empty());

    let mut events = h.core.subscribe_events();
    let thread = h
        .core
        .start_thread(&target, message("$write-docs $disabled"))
        .await
        .unwrap();
    wait_for_status(&mut events, &thread.thread_id, ThreadLifecycleStatus::Idle).await;
    let first = h.last_turn_start();
    let input = first["message"]["params"]["input"].as_array().unwrap();
    assert_eq!(input.len(), 2);
    assert_eq!(
        input[1],
        serde_json::json!({"type":"skill","name":"write-docs","path":"/skills/docs/SKILL.md"})
    );

    let target = ConversationTarget::session(&thread.thread_id);
    let status =
        serde_json::to_value(h.core.inspect(&target, Inspection::Status).await.unwrap()).unwrap();
    assert_eq!(status["context"]["used"], 240);
    assert_eq!(status["windows"][0]["usedPercent"], 71);
    let mcp =
        serde_json::to_value(h.core.inspect(&target, Inspection::Mcp).await.unwrap()).unwrap();
    assert_eq!(mcp["servers"][0]["error"], "not signed in");
    assert_eq!(mcp["servers"][1]["tools"][0], "find");
    assert_eq!(h.request_messages("turn/start").len(), 1);
    h.core.shutdown().await.unwrap();
}

mod context_usage {
    use super::*;
    use relay_lib::codex::inspection::Inspection;
    use serde_json::{Value, json};

    async fn status(h: &Harness, id: &str) -> Value {
        let result = h
            .core
            .inspect(&ConversationTarget::session(id), Inspection::Status)
            .await
            .unwrap();
        let status = serde_json::to_value(result).unwrap();
        assert_eq!(
            status["windows"][0],
            json!({
                "usedPercent": 71, "windowDurationMins": 300, "resetsAt": 400
            })
        );
        status["context"].clone()
    }

    #[tokio::test]
    async fn resume_replays_existing_usage_and_live_updates_replace_it() {
        // No Relay cache exists for this previously saved conversation.
        let (mut h, _, id) = closed_thread("complete").await;
        h.restart("usage_replay").await;
        h.core.open_thread(&id).await.unwrap();
        assert_eq!(
            status(&h, &id).await,
            json!({
                "used":46, "capacity":9500, "source":"historical"
            })
        );
        let fork = h.core.fork_thread(&id).await.unwrap();
        assert_eq!(status(&h, &fork.thread_id).await, Value::Null);
        assert_eq!(h.request_messages("turn/start").len(), 1);

        let mut events = h.core.subscribe_events();
        h.core.send_message(&id, "$write-docs", &[]).await.unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        let live = json!({"used":240, "capacity":10000, "source":"live"});
        assert_eq!(status(&h, &id).await, live);
        let synced = h.core.resync_thread(&id).await.unwrap();
        assert_eq!(serde_json::to_value(synced.context_usage).unwrap(), live);

        // A server with no resume notification still has the last locally
        // verified reading. Opening /status never starts another turn.
        h.restart("complete").await;
        let history = json!({"used":240, "capacity":10000, "source":"historical"});
        assert_eq!(status(&h, &id).await, history);
        h.core.open_thread(&id).await.unwrap();
        assert_eq!(status(&h, &id).await, history);
        assert_eq!(h.request_messages("turn/start").len(), 2);

        let mut events = h.core.subscribe_events();
        h.core
            .send_message(&id, "no measurement", &[])
            .await
            .unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        let synced = h.core.resync_thread(&id).await.unwrap();
        assert_eq!(serde_json::to_value(synced.context_usage).unwrap(), history);
        h.core.compact_thread(&id).await.unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        assert_eq!(status(&h, &id).await, Value::Null);
        h.restart("complete").await;
        assert_eq!(status(&h, &id).await, Value::Null);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn refresh_cannot_overtake_final_usage_or_server_resolutions() {
        for queued in [false, true] {
            finish_during_refresh(queued).await;
        }
    }

    async fn finish_during_refresh(queued: bool) {
        let (h, path) = harness("finish_during_refresh").await;
        let project = add_project(&h.core, &path).await;
        let mut events = h.core.subscribe_events();
        let id = h
            .core
            .start_thread(&ConversationTarget::project(project.id), message("first"))
            .await
            .unwrap()
            .thread_id;
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Ok(event) = events.recv().await {
                if let CoreEvent::Thread {event, ..} = event
                    && matches!(event.as_ref(), ThreadEvent::PendingRequestsChanged { pending_requests } if pending_requests.len() == 2) {
                    break;
                }
            }
            if queued {
                h.core.queue_message(&id, "next", &[], "turn-1").await.unwrap();
            }
            let refreshed = h.core.resync_thread(&id).await.unwrap();
            assert!(refreshed.pending_requests.is_empty());
            while let Ok(event) = events.recv().await {
                if let CoreEvent::Thread {event, ..} = event
                    && matches!(event.as_ref(), ThreadEvent::TitleChanged { title } if title == "refreshed") {
                    break;
                }
            }
        }).await.unwrap();
        let snap = h.core.open_thread(&id).await.unwrap();
        assert_eq!(
            json!([snap.context_usage, snap.turns[0].resolved]),
            json!([
                {"used":73, "capacity":10000, "source":if queued { "historical" } else { "live" }},
                [{"category":"userInput","outcome":"resolved"}]
            ])
        );
        if queued {
            assert_eq!(snap.active_turn_id.as_deref(), Some("turn-2"));
            assert!(snap.turns[1].resolved.is_empty());
        }
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn cache_write_failure_does_not_lose_live_usage_or_block_delivery() {
        let (h, _, id) = closed_thread("complete").await;
        h.core.open_thread(&id).await.unwrap();
        let conn = rusqlite::Connection::open(h._dir.path().join("relay.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_usage BEFORE INSERT ON context_usage
             BEGIN SELECT RAISE(FAIL, 'unavailable'); END;",
        )
        .unwrap();
        let mut events = h.core.subscribe_events();
        h.core.send_message(&id, "$write-docs", &[]).await.unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        assert_eq!(
            status(&h, &id).await,
            json!({
                "used":240, "capacity":10000, "source":"live"
            })
        );
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn compact_keeps_the_new_reading_reported_before_item_completion() {
        let (mut h, _, id) = closed_thread("usage_compact").await;
        h.core.open_thread(&id).await.unwrap();
        let mut events = h.core.subscribe_events();
        h.core.compact_thread(&id).await.unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        assert_eq!(
            status(&h, &id).await,
            json!({
                "used":6205, "capacity":9500, "source":"live"
            })
        );
        h.restart("complete").await;
        h.core.open_thread(&id).await.unwrap();
        assert_eq!(
            status(&h, &id).await,
            json!({
                "used":6205, "capacity":9500, "source":"historical"
            })
        );
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_defaults_are_read_without_creating_a_thread_or_returning_the_full_config() {
    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let defaults = h
        .core
        .codex_defaults(&ConversationTarget::project(project.id))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(defaults).unwrap(),
        serde_json::json!({
            "model": "gpt-5-mini", "thinking": "xhigh", "approvalPreset": "autoReview"
        })
    );
    let log = std::fs::read_to_string(h._dir.path().join("fake-codex.jsonl")).unwrap();
    assert!(!log.contains("thread/start"));
    assert!(!log.contains("turn/start"));
    assert!(
        h.core
            .codex_defaults(&ConversationTarget::project(project.id + 1))
            .await
            .is_err()
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn facade_covers_draft_start_stream_compact_fork_goal_archive_and_delete() {
    let (harness, project_dir) = harness("complete").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();

    let project = add_project(core, &project_dir).await;
    let old = core
        .save_draft(&ConversationTarget::project(project.id), message("draft"))
        .await
        .unwrap();
    assert_eq!(
        core.get_draft(&ConversationTarget::project(project.id))
            .await
            .unwrap()
            .unwrap()
            .input
            .text,
        "draft"
    );

    let target = ConversationTarget::project(project.id);
    let draft = core
        .save_draft(&target, message("hello from Relay"))
        .await
        .unwrap();
    assert!(
        core.start_draft(&target, draft.input.clone(), old.revision)
            .await
            .is_err()
    );
    assert_eq!(
        core.get_draft(&target).await.unwrap().as_ref(),
        Some(&draft)
    );
    let started = core
        .start_draft(&target, draft.input, draft.revision)
        .await
        .unwrap();
    let thread_id = started.thread_id.clone();
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Idle).await;
    assert!(
        core.get_draft(&ConversationTarget::project(project.id))
            .await
            .unwrap()
            .is_none()
    );

    let snapshot = core.open_thread(&thread_id).await.unwrap();
    assert!(snapshot.items.iter().any(|item| matches!(
        &item.kind,
        relay_lib::core::model::TimelineItemKind::AssistantMessage { text }
            if text.contains("Echo: hello from Relay")
    )));
    assert_eq!(
        core.get_settings().await.unwrap().last_thread_id.as_deref(),
        None,
        "Loading a thread must not change navigation"
    );

    let compacted = core
        .send_message(&thread_id, "  /compact  ", &[])
        .await
        .unwrap();
    assert!(matches!(compacted, SendOutcome::Compacted));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let snapshot = core.open_thread(&thread_id).await.unwrap();
        if snapshot.items.iter().any(|item| {
            matches!(
                item.kind,
                relay_lib::core::model::TimelineItemKind::ContextCompaction
            )
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for compaction marker"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let options = ThreadOptions {
        model: Some("gpt-5".to_string()),
        thinking: Some("high".to_string()),
        approval_preset: ApprovalPreset::WorkspaceWrite,
        plan_mode: true,
    };
    let mut option_events = core.subscribe_events();
    let updated = core
        .set_thread_options(&thread_id, options.clone())
        .await
        .unwrap();
    assert_eq!(updated.options, options);
    let mut option_seq = None;
    while let Ok(update) = option_events.try_recv() {
        if let CoreEvent::Thread { seq, event, .. } = update
            && matches!(event.as_ref(), ThreadEvent::OptionsChanged { .. })
        {
            option_seq = Some(seq);
            break;
        }
    }
    assert_eq!(option_seq, Some(updated.seq));

    let goal = core
        .set_goal(&thread_id, "Finish the facade integration test")
        .await
        .unwrap();
    assert_eq!(
        goal.as_ref().map(|goal| goal.objective.as_str()),
        Some("Finish the facade integration test")
    );

    let stale = core
        .queue_message(&thread_id, "late queue request", &[], "turn-1")
        .await
        .unwrap_err();
    assert_eq!(stale.code, codes::THREAD_NOT_ACTIVE);

    assert_eq!(
        core.delete_thread(&thread_id).await.unwrap_err().code,
        codes::ARCHIVE_RUNNING
    );
    core.clear_goal(&thread_id).await.unwrap();

    let forked = core.fork_thread(&thread_id).await.unwrap();
    assert_ne!(forked.thread_id, thread_id);
    let sessions = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
        )
        .await
        .unwrap();
    assert!(
        sessions
            .iter()
            .any(|summary| summary.session.thread_id == forked.thread_id)
    );

    core.archive_thread(&thread_id).await.unwrap();
    let archived = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
        )
        .await
        .unwrap()
        .into_iter()
        .find(|summary| summary.session.thread_id == thread_id)
        .unwrap();
    assert!(archived.session.archived_at.is_some());
    let error = core.open_thread(&thread_id).await.unwrap_err();
    assert_eq!(error.code, codes::THREAD_NOT_READY);

    core.unarchive_thread(&thread_id).await.unwrap();
    core.open_thread(&thread_id).await.unwrap();
    core.delete_thread(&forked.thread_id).await.unwrap();
    let sessions = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
        )
        .await
        .unwrap();
    assert!(
        !sessions
            .iter()
            .any(|summary| summary.session.thread_id == forked.thread_id)
    );

    core.shutdown().await.unwrap();
    assert!(!core.has_running_threads().await);
}

#[tokio::test]
async fn delete_thread_cleans_session_when_codex_reports_missing() {
    let (harness, project_dir) = harness("complete").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &project_dir).await;
    let started = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("delete after external removal"),
        )
        .await
        .unwrap();
    wait_for_status(&mut events, &started.thread_id, ThreadLifecycleStatus::Idle).await;

    let state_path = harness
        ._dir
        .path()
        .join("state")
        .join(format!("{}.json", started.thread_id));
    std::fs::remove_file(state_path).unwrap();

    core.delete_thread(&started.thread_id).await.unwrap();
    assert!(
        !core
            .list_sessions(
                SessionScope::Project {
                    project_id: project.id
                },
                true
            )
            .await
            .unwrap()
            .iter()
            .any(|summary| summary.session.thread_id == started.thread_id)
    );
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn new_session_is_not_marked_missing_before_codex_indexes_it() {
    let (harness, project_dir) = harness("lag_index").await;
    let core = &harness.core;
    let project = add_project(core, &project_dir).await;
    let started = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("fresh session message"),
        )
        .await
        .unwrap();

    // Codex can lag behind `thread/start` before the rollout appears in `thread/list`.
    // The live runtime is authoritative while that index catches up.
    let sessions = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
        )
        .await
        .unwrap();
    let summary = sessions
        .iter()
        .find(|summary| summary.session.thread_id == started.thread_id)
        .expect("new session should remain listed");
    assert!(!summary.session.missing);
    assert_eq!(summary.title, "fresh session message");
    assert_eq!(summary.preview, "fresh session message");

    let opened = core.open_thread(&started.thread_id).await.unwrap();
    assert_eq!(opened.thread_id, started.thread_id);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn archived_history_reads_all_turns_without_resuming_or_enabling_writes() {
    let (harness, project_dir) = harness("complete").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &project_dir).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.send_message(&id, "second", &[]).await.unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;

    let error = core.read_archived_thread(&id).await.unwrap_err();
    assert_eq!(error.code, codes::INVALID_REQUEST);
    let error = core.read_archived_thread("unknown").await.unwrap_err();
    assert_eq!(error.code, codes::SESSION_NOT_FOUND);
    core.archive_thread(&id).await.unwrap();
    let log = harness._dir.path().join("fake-codex.jsonl");
    let before = std::fs::read_to_string(&log).unwrap();
    let history = core.read_archived_thread(&id).await.unwrap();
    let messages: Vec<_> = history
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            TimelineItemKind::UserMessage { text, .. }
            | TimelineItemKind::AssistantMessage { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["first", "Echo: first", "second", "Echo: second"]);

    let error = core.send_message(&id, "blocked", &[]).await.unwrap_err();
    assert_eq!(error.code, codes::THREAD_NOT_READY);
    let error = core
        .queue_message(&id, "blocked", &[], "turn-1")
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::THREAD_NOT_READY);
    let error = core
        .steer_message(&id, "blocked", &[], "turn-1")
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::THREAD_NOT_READY);
    let after = std::fs::read_to_string(&log).unwrap();
    let mut calls = Vec::new();
    for line in after[before.len()..].lines() {
        let entry: serde_json::Value = serde_json::from_str(line).unwrap();
        let message = &entry["message"];
        let Some(method) = message["method"].as_str() else {
            continue;
        };
        if method.starts_with("thread/") || method.starts_with("turn/") {
            calls.push(method.to_string());
            assert_eq!(message["params"]["threadId"], id);
            let params = &message["params"];
            match calls.len() {
                1 => assert_eq!(params["includeTurns"], false),
                2 => {
                    assert_eq!(params["itemsView"], "full");
                    assert_eq!(params["sortDirection"], "asc");
                }
                3 => {
                    assert_eq!(params["itemsView"], "notLoaded");
                    assert_eq!(params["sortDirection"], "desc");
                }
                _ => panic!("unexpected history RPC {method}"),
            }
        }
    }
    assert_eq!(
        calls,
        ["thread/read", "thread/turns/list", "thread/turns/list"]
    );
    assert!(
        core.list_sessions(
            SessionScope::Project {
                project_id: project.id
            },
            false
        )
        .await
        .unwrap()
        .is_empty()
    );
    core.unarchive_thread(&id).await.unwrap();
    let restored = core.open_thread(&id).await.unwrap();
    assert_eq!(restored.items, history.items);
    assert!(!restored.read_only);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn startup_sync_adopts_an_archive_before_the_live_event_arrives() {
    let (h, _, id) = closed_thread("archive_events").await;
    let core = &h.core;
    core.open_thread(&id).await.unwrap();
    let state = h._dir.path().join("state");
    std::fs::write(state.join("hold-rename"), "").unwrap();
    let remote = || {
        let file = state.join(format!("{id}.json"));
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(file).unwrap()).unwrap()
    };
    let other = core.clone();
    let thread = id.clone();
    let rename = tokio::spawn(async move { other.rename_thread(&thread, "archive").await });
    tokio::time::timeout(Duration::from_secs(3), async {
        while !state.join("archive-sent").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(remote()["archived"], true);
    core.bootstrap().await;
    let local = core.visible_session(&id).unwrap();
    assert!(local.is_archived() && !local.codex_archive_pending);
    std::fs::write(state.join("release-rename"), "").unwrap();
    rename.await.unwrap().unwrap();
    core.shutdown().await.unwrap();
    core.bootstrap().await;
    assert!(h.request_messages("thread/unarchive").is_empty());
    assert!(h.request_messages("thread/archive").is_empty());
    assert_eq!(remote()["archived"], true);
    assert_eq!(
        core.visible_session(&id).unwrap().archived_at,
        local.archived_at
    );
}

#[tokio::test]
async fn archive_leaves_active_runtime_and_queue_untouched() {
    let (harness, project_dir) = harness("hold_first").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &project_dir).await;
    let started = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("first turn"),
        )
        .await
        .unwrap();
    wait_for_status(
        &mut events,
        &started.thread_id,
        ThreadLifecycleStatus::Running,
    )
    .await;
    core.queue_message(&started.thread_id, "must stay queued", &[], "turn-1")
        .await
        .unwrap();

    assert_eq!(
        core.archive_thread(&started.thread_id)
            .await
            .unwrap_err()
            .code,
        codes::ARCHIVE_RUNNING
    );
    assert_eq!(
        core.delete_thread_if_idle(&started.thread_id)
            .await
            .unwrap_err()
            .code,
        codes::ARCHIVE_RUNNING
    );
    assert_eq!(
        core.delete_thread(&started.thread_id)
            .await
            .unwrap_err()
            .code,
        codes::ARCHIVE_RUNNING
    );
    assert_eq!(
        core.delete_with_trash(&started.thread_id, "invalid")
            .await
            .unwrap_err()
            .code,
        codes::ARCHIVE_RUNNING
    );
    assert_eq!(
        core.remove_project(project.id).await.unwrap_err().code,
        codes::PROJECT_BUSY
    );
    assert_eq!(
        core.rename_project(project.id, "Still running")
            .await
            .unwrap()
            .display_name,
        "Still running"
    );
    assert!(harness.request_messages("thread/delete").is_empty());
    assert!(harness.request_messages("turn/interrupt").is_empty());
    assert!(harness.request_messages("thread/archive").is_empty());
    assert_eq!(harness.request_messages("turn/start").len(), 1);
    let live = core.open_thread(&started.thread_id).await.unwrap();
    assert_eq!(live.active_turn_id.as_deref(), Some("turn-1"));
    assert_eq!(live.queue[0].text, "must stay queued");

    let archived = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
        )
        .await
        .unwrap()
        .into_iter()
        .find(|summary| summary.session.thread_id == started.thread_id)
        .unwrap();
    assert!(archived.session.archived_at.is_none());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn cleanup_failure_does_not_resubmit_an_accepted_message() {
    let (harness, project_dir) = harness("approval").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &project_dir).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::WaitingApproval).await;
    core.queue_message(&id, "only once", &[], "turn-1")
        .await
        .unwrap();

    // Each turn waits for approval so the test can stop after a single failed cleanup.
    let db = rusqlite::Connection::open(harness._dir.path().join("relay.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_cleanup BEFORE DELETE ON queue_items
         BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
    )
    .unwrap();
    interrupt_and_resume(core, &id).await;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::WaitingApproval).await;
    db.execute_batch("DROP TRIGGER fail_cleanup;").unwrap();
    core.interrupt_thread(&id).await.unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Interrupted).await;

    let history = core.resync_thread(&id).await.unwrap();
    core.shutdown().await.unwrap();
    let copies = history.items.iter().filter(|item| {
        matches!(&item.kind, TimelineItemKind::UserMessage { text, .. } if text == "only once")
    }).count();
    assert_eq!(copies, 1, "the accepted batch was delivered twice");
    let remaining: i64 = db
        .query_row("SELECT count(*) FROM queue_items", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        remaining, 0,
        "cleanup should retry without another dispatch"
    );
}

#[tokio::test]
async fn compact_leaves_restored_messages_queued() {
    let (harness, project_dir) = harness("hold_first").await;
    let core = &harness.core;
    let project = add_project(core, &project_dir).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    let queued = core
        .queue_message(&id, "must stay queued", &[], "turn-1")
        .await
        .unwrap();
    let mut stopped = core.subscribe_events();
    core.interrupt_thread(&id).await.unwrap();
    wait_for_status(&mut stopped, &id, ThreadLifecycleStatus::Interrupted).await;
    assert!(core.needs_quit_confirmation().await);
    core.archive_thread(&id).await.unwrap();
    core.unarchive_thread(&id).await.unwrap();
    let before = core.open_thread(&id).await.unwrap();
    assert_eq!(before.queue[0].id, queued.id);
    assert_eq!(before.queue[0].pause, Some(QueuePause::Stopped));

    let mut events = core.subscribe_events();
    core.compact_thread(&id).await.unwrap();
    // The fixture completes compaction with a turn/completed notification.
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let after = core.resync_thread(&id).await.unwrap();
    core.shutdown().await.unwrap();
    assert!(
        after
            .items
            .iter()
            .any(|item| matches!(item.kind, TimelineItemKind::ContextCompaction))
    );
    assert_eq!(after.queue, before.queue);
}

#[tokio::test]
async fn unindexed_fork_remains_openable_after_runtime_closes() {
    let (harness, project_dir) = harness("lag_index").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &project_dir).await;
    let parent = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    // This fixture keeps the first turn running until explicitly stopped.
    core.interrupt_thread(&parent.thread_id).await.unwrap();
    wait_for_status(
        &mut events,
        &parent.thread_id,
        ThreadLifecycleStatus::Interrupted,
    )
    .await;
    let fork = core.fork_thread(&parent.thread_id).await.unwrap();
    core.shutdown().await.unwrap();

    let sessions = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
        )
        .await
        .unwrap();
    let summary = sessions
        .iter()
        .find(|s| s.session.thread_id == fork.thread_id)
        .unwrap();
    let opened = core.open_thread(&fork.thread_id).await;
    core.shutdown().await.unwrap();
    assert_eq!(
        opened.expect("the fork has readable history").thread_id,
        fork.thread_id
    );
    assert!(!summary.session.missing);
}

#[tokio::test]
async fn late_open_does_not_overwrite_newer_draft_selection() {
    use relay_lib::core::model::SettingsUpdate;
    let (harness, project_dir) = harness("slow_open").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &project_dir).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.shutdown().await.unwrap();

    let opening = tokio::spawn({
        let core = core.clone();
        async move { core.open_thread(&id).await.unwrap() }
    });
    wait_for_rpc(&harness, "thread/resume").await;
    // The user selects New thread while the original thread is still loading.
    let changed = core
        .update_settings(SettingsUpdate {
            last_project_id: Some(project.id),
            clear_last_thread: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(changed.last_thread_id.is_none());
    opening.await.unwrap();
    let settings = core.get_settings().await.unwrap();
    core.shutdown().await.unwrap();
    assert!(settings.last_thread_id.is_none());
}

#[tokio::test]
async fn active_goal_sends_only_effort_to_codex_before_saving_the_edit() {
    let (h, path) = harness("hold_first").await;
    let project = add_project(&h.core, &path).await;
    let thread = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = &thread.thread_id;
    h.core.set_goal(id, "Keep going").await.unwrap();
    let high = ThreadOptions {
        thinking: Some("high".into()),
        ..thread.options.clone()
    };
    h.core.set_thread_options(id, high.clone()).await.unwrap();
    h.core.set_thread_options(id, high.clone()).await.unwrap();
    let invalid = ThreadOptions {
        thinking: Some("unsupported".into()),
        ..thread.options.clone()
    };
    assert!(h.core.set_thread_options(id, invalid).await.is_err());
    assert_eq!(h.core.visible_session(id).unwrap().options, high);
    assert_eq!(h.core.open_thread(id).await.unwrap().options, high);
    h.core.set_thread_options(id, thread.options).await.unwrap();
    let updates = h.requests_for_thread("thread/settings/update", id);
    assert_eq!(updates.len(), 3);
    for (request, effort) in updates.iter().zip(["high", "unsupported", "medium"]) {
        assert_eq!(
            request["params"],
            serde_json::json!({ "threadId": id, "effort": effort })
        );
    }
    assert_eq!(h.count_rpc("turn/start"), 1);
    assert_eq!(h.count_rpc("turn/steer"), 0);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn live_session_edits_and_queue_removal_use_the_same_interface_as_the_shell() {
    use relay_lib::core::model::Attachment;
    let (harness, project_dir) = harness("hold_first").await;
    let core = &harness.core;
    let project = add_project(core, &project_dir).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    core.rename_thread(&id, "  Renamed  ").await.unwrap();
    assert_eq!(
        core.open_thread(&id).await.unwrap().title.as_deref(),
        Some("Renamed")
    );
    assert_eq!(
        core.rename_thread(&id, " ").await.unwrap_err().code,
        codes::INVALID_REQUEST
    );
    assert_eq!(
        core.rename_thread("unknown", "name")
            .await
            .unwrap_err()
            .code,
        codes::SESSION_NOT_FOUND
    );
    let initial = core.visible_session(&id).unwrap().options;
    for changed in [
        ThreadOptions {
            model: Some("gpt-5".into()),
            ..initial.clone()
        },
        ThreadOptions {
            approval_preset: ApprovalPreset::WorkspaceWrite,
            ..initial.clone()
        },
        ThreadOptions {
            plan_mode: true,
            ..initial.clone()
        },
    ] {
        assert_eq!(
            core.set_thread_options(&id, changed)
                .await
                .unwrap_err()
                .code,
            codes::OPTIONS_BUSY
        );
        assert_eq!(core.visible_session(&id).unwrap().options, initial);
    }
    let options = ThreadOptions {
        thinking: Some("high".into()),
        ..initial
    };
    core.set_thread_options(&id, options.clone()).await.unwrap();
    let files = vec![Attachment {
        path: "/tmp/one.png".into(),
        ..Default::default()
    }];
    let first = core
        .queue_message(&id, "first queued", &files, "turn-1")
        .await
        .unwrap();
    let second = core
        .queue_message(&id, "second queued", &[], "turn-1")
        .await
        .unwrap();
    assert_eq!(
        core.open_thread(&id).await.unwrap().queue,
        vec![first.clone(), second.clone()]
    );
    core.remove_queue_item(&id, second.id).await.unwrap();
    assert!(core.remove_queue_item(&id, second.id).await.is_err());
    assert!(
        core.queue_message(&id, "/compact", &[], "turn-1")
            .await
            .is_err()
    );
    assert!(
        core.steer_message(&id, "/compact", &[], "turn-1")
            .await
            .is_err()
    );
    core.shutdown().await.unwrap();
    let reopened = core.open_thread(&id).await.unwrap();
    assert_eq!(reopened.options, options);
    assert!(reopened.queue.is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn removing_a_project_cancels_an_inflight_resume_and_keeps_history() {
    let (harness, path) = harness("slow_open").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.shutdown().await.unwrap();

    let opening = tokio::spawn({
        let core = core.clone();
        let id = id.clone();
        async move { core.open_thread(&id).await }
    });
    wait_for_rpc(&harness, "thread/resume").await;
    core.remove_project(project.id).await.unwrap();
    let restored = add_project(core, &path).await;
    let result = tokio::time::timeout(Duration::from_secs(2), opening)
        .await
        .expect("removal should cancel the outstanding resume")
        .unwrap();
    assert_eq!(result.unwrap_err().code, codes::PROJECT_NOT_FOUND);
    let sessions = core
        .list_sessions(
            SessionScope::Project {
                project_id: restored.id,
            },
            true,
        )
        .await
        .unwrap();
    assert_eq!(sessions[0].session.thread_id, id);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_removal_is_blocked_during_creation_and_the_first_turn() {
    let (harness, path) = harness("delayed_start").await;
    let core = &harness.core;
    let project = add_project(core, &path).await;
    let starting = tokio::spawn({
        let core = core.clone();
        async move {
            core.start_thread(&ConversationTarget::project(project.id), message("first"))
                .await
        }
    });
    wait_for_rpc(&harness, "thread/start").await;

    assert_eq!(
        core.remove_project(project.id).await.unwrap_err().code,
        codes::PROJECT_BUSY
    );
    assert_eq!(core.list_projects().await.unwrap()[0].id, project.id);
    std::fs::write(harness._dir.path().join("state/release-start"), "").unwrap();
    starting.await.unwrap().unwrap();
    assert!(core.has_running_threads().await);
    assert_eq!(
        core.remove_project(project.id).await.unwrap_err().code,
        codes::PROJECT_BUSY
    );
    assert!(harness.request_messages("turn/interrupt").is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn selecting_second_amendment_sends_that_exact_choice() {
    use relay_lib::core::model::{PendingRequestKind, PendingResponse};
    let (harness, path) = harness("approval_choices").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::WaitingApproval).await;
    assert_eq!(
        core.archive_thread(&id).await.unwrap_err().code,
        codes::ARCHIVE_WAITING
    );
    assert_eq!(
        core.delete_thread_if_idle(&id).await.unwrap_err().code,
        codes::ARCHIVE_WAITING
    );
    assert!(harness.request_messages("thread/delete").is_empty());
    assert!(harness.request_messages("turn/interrupt").is_empty());
    let snapshot = core.open_thread(&id).await.unwrap();
    let request = &snapshot.pending_requests[0];
    let PendingRequestKind::CommandApproval { decisions, .. } = &request.kind else {
        panic!("expected a command approval")
    };
    assert_ne!(decisions[0].id, decisions[1].id);
    assert_ne!(decisions[0].description, decisions[1].description);
    core.respond_pending(
        &id,
        &request.request_id,
        PendingResponse::Approval {
            decision: decisions[1].id.clone(),
        },
    )
    .await
    .unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.shutdown().await.unwrap();
    let log = std::fs::read_to_string(harness._dir.path().join("fake-codex.jsonl")).unwrap();
    let decision = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find_map(|entry| entry["message"]["result"].get("decision").cloned())
        .unwrap();
    assert_eq!(
        decision,
        serde_json::json!({
            "acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["echo"]}
        })
    );
}

#[tokio::test]
async fn lost_first_reply_keeps_completed_history_and_draft_without_resending() {
    let (harness, path) = harness("lost_first_reply").await;
    let core = &harness.core;
    let project = add_project(core, &path).await;
    let options = DraftOptions {
        approval_preset: Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite)),
        ..Default::default()
    };
    let draft = core
        .save_draft(
            &ConversationTarget::project(project.id),
            DraftInput {
                options: options.clone(),
                ..message("first")
            },
        )
        .await
        .unwrap();
    let error = core
        .start_thread(
            &ConversationTarget::project(project.id),
            DraftInput {
                options,
                ..message("first")
            },
        )
        .await
        .unwrap_err();
    let sessions = core
        .list_sessions(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
        )
        .await
        .unwrap();
    assert_eq!(sessions.len(), 1, "the first turn may already have run");
    assert_eq!(error.code, codes::DELIVERY_UNCERTAIN);
    assert_eq!(
        core.get_draft(&ConversationTarget::project(project.id))
            .await
            .unwrap(),
        Some(draft)
    );
    assert_eq!(
        sessions[0].session.options.approval_preset,
        ApprovalPreset::WorkspaceWrite
    );
    let id = &sessions[0].session.thread_id;
    let target = ConversationTarget::project(project.id);
    let receipts = core.delivery_receipts(&target).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].thread_id, *id);
    assert_eq!(
        core.start_thread(&target, message("first"))
            .await
            .unwrap_err()
            .code,
        codes::DELIVERY_UNCERTAIN
    );
    assert_eq!(
        core.resolve_delivery(&receipts[0].client_id, ReceiptAction::Retry)
            .await
            .unwrap(),
        ReceiptOutcome::Delivered
    );
    assert!(core.get_draft(&target).await.unwrap().is_none());
    let refreshed = core.resync_thread(id).await.unwrap();
    assert_eq!(refreshed.status, ThreadLifecycleStatus::Idle);
    assert!(!refreshed.items.is_empty());
    core.shutdown().await.unwrap();
    let reopened = core.open_thread(id).await.unwrap();
    assert_eq!(reopened.status, ThreadLifecycleStatus::Idle);
    assert!(reopened.items.iter().any(
        |item| matches!(&item.kind, TimelineItemKind::UserMessage { text, .. } if text == "first")
    ));
    core.shutdown().await.unwrap();
    let log = std::fs::read_to_string(harness._dir.path().join("fake-codex.jsonl")).unwrap();
    assert_eq!(log.matches("\"turn/start\"").count(), 1);
    assert!(!log.contains("thread/delete"));
}

async fn interrupt_and_resume(core: &RelayCore, id: &str) {
    let mut events = core.subscribe_events();
    core.interrupt_thread(id).await.unwrap();
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Interrupted).await;
    core.resume_queue(id, None).await.unwrap();
}

#[tokio::test]
async fn unknown_project_receipt_waits_for_explicit_retry_or_cancel_on_the_original_thread() {
    for action in [ReceiptAction::Retry, ReceiptAction::Cancel] {
        let (mut h, path) = harness("lost_first_reply").await;
        let target = ConversationTarget::project(add_project(&h.core, &path).await.id);
        let draft = h
            .core
            .save_draft(&target, message("same text"))
            .await
            .unwrap();
        assert_eq!(
            h.core
                .start_draft(&target, draft.input.clone(), draft.revision)
                .await
                .unwrap_err()
                .code,
            codes::DELIVERY_UNCERTAIN
        );
        let receipt = h.core.delivery_receipts(&target).unwrap().pop().unwrap();
        let path = h
            ._dir
            .path()
            .join(format!("state/{}.json", receipt.thread_id));
        let mut history: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        history["turns"][0]["items"][0]["clientId"] = uuid::Uuid::new_v4().to_string().into();
        std::fs::write(&path, history.to_string()).unwrap();
        let saved = h
            .core
            .save_draft(&target, draft.input.clone())
            .await
            .unwrap();
        assert_eq!(
            h.core
                .start_draft(&target, saved.input, saved.revision)
                .await
                .unwrap_err()
                .code,
            codes::DELIVERY_UNCERTAIN
        );
        let retry = action == ReceiptAction::Retry;
        let replacement = if retry {
            h.core.clear_draft(&target).await.unwrap();
            None
        } else {
            Some(
                h.core
                    .save_draft(&target, message("new work"))
                    .await
                    .unwrap(),
            )
        };
        h.restart("complete").await;
        let core = &h.core;
        assert_eq!(
            core.delivery_receipts(&target).unwrap(),
            std::slice::from_ref(&receipt)
        );
        let held = core.held_drafts(&target).unwrap();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].revision, draft.revision);
        assert_eq!(held[0].input, draft.input);
        assert_eq!(held[0].held_receipt_id.as_ref(), Some(&receipt.client_id));
        assert_eq!(
            core.resolve_delivery(&receipt.client_id, ReceiptAction::Check)
                .await
                .unwrap(),
            ReceiptOutcome::Unknown
        );
        assert_eq!(h.count_rpc("turn/start"), 1);
        assert_eq!(
            core.discard_held_draft(&target, draft.revision)
                .unwrap_err()
                .code,
            codes::DELIVERY_UNCERTAIN
        );
        let outcome = core
            .resolve_delivery(&receipt.client_id, action)
            .await
            .unwrap();
        assert_eq!(
            outcome,
            if retry {
                ReceiptOutcome::Retried
            } else {
                ReceiptOutcome::Cancelled
            }
        );
        assert_eq!(h.count_rpc("thread/start"), 1);
        assert_eq!(
            h.requests_for_thread("turn/start", &receipt.thread_id)
                .len(),
            if retry { 2 } else { 1 }
        );
        assert!(core.delivery_receipts(&target).unwrap().is_empty());
        assert!(core.held_drafts(&target).unwrap().is_empty());
        assert_eq!(core.get_draft(&target).await.unwrap(), replacement);
        assert_eq!(
            core.visible_session(&receipt.thread_id)
                .unwrap()
                .last_sent_at
                .is_some(),
            retry
        );
        core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn crash_recovery_discards_paused_queue_without_erasing_drafts() {
    let (h, path) = harness("hold_first").await;
    let project = ConversationTarget::project(add_project(&h.core, &path).await.id);
    let id = h
        .core
        .start_thread(&project, message("first"))
        .await
        .unwrap()
        .thread_id;
    h.core
        .queue_message(&id, "unattempted", &[], "turn-1")
        .await
        .unwrap();
    let mut events = h.core.subscribe_events();
    h.core.interrupt_thread(&id).await.unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Interrupted).await;
    let target = ConversationTarget::session(&id);
    let draft = h
        .core
        .save_draft(&target, message("keep me"))
        .await
        .unwrap();
    assert!(!h.core.has_running_threads().await);
    assert!(h.core.needs_quit_confirmation().await);
    // Simulate process death by skipping the normal shutdown path.
    drop(h.core);
    let core = open_core(&h._dir, "complete");
    assert!(!core.needs_quit_confirmation().await);
    assert!(core.open_thread(&id).await.unwrap().queue.is_empty());
    assert_eq!(core.get_draft(&target).await.unwrap(), Some(draft));
    assert!(core.delivery_receipts(&target).unwrap().is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn lost_queue_reply_survives_reopen_without_automatic_redelivery() {
    let (harness, path) = harness("lost_queue_reply").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let first = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = &first.thread_id;
    let queued = core
        .queue_message(
            id,
            "only once",
            &[],
            first.active_turn_id.as_deref().unwrap(),
        )
        .await
        .unwrap();
    interrupt_and_resume(core, id).await;
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Error).await;
    core.shutdown().await.unwrap();

    let reopened = core.open_thread(id).await.unwrap();
    assert!(reopened.queue.is_empty());
    let target = ConversationTarget::session(id);
    let receipts = core.delivery_receipts(&target).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].queue_id, Some(queued.id));
    assert_eq!(
        core.resolve_delivery(&receipts[0].client_id, ReceiptAction::Check)
            .await
            .unwrap(),
        ReceiptOutcome::Delivered
    );
    let mut events = core.subscribe_events();
    core.send_message(id, "new work", &[]).await.unwrap();
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    let history = core.resync_thread(id).await.unwrap();
    assert_eq!(history.queue, reopened.queue);
    let copies = history.items.iter().filter(|item| {
        matches!(&item.kind, TimelineItemKind::UserMessage { text, .. } if text == "only once")
    }).count();
    assert_eq!(copies, 1);
    assert!(core.delivery_receipts(&target).unwrap().is_empty());
    assert!(core.open_thread(id).await.unwrap().queue.is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn late_completion_and_stale_actions_cannot_affect_the_next_turn() {
    let (harness, path) = harness("duplicate_completion").await;
    let core = &harness.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let first = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = &first.thread_id;
    let turn = first.active_turn_id.as_deref().unwrap();
    core.queue_message(id, "second", &[], turn).await.unwrap();
    interrupt_and_resume(core, id).await;
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let CoreEvent::Thread { event, .. } = events.recv().await.unwrap()
              && matches!(event.as_ref(), ThreadEvent::TitleChanged { title } if title == "after duplicate") {
                break;
            }
        }
    }).await.unwrap();

    let second = core.open_thread(id).await.unwrap();
    assert_eq!(second.active_turn_id.as_deref(), Some("turn-2"));
    assert_eq!(second.status, ThreadLifecycleStatus::Running);
    assert_eq!(
        core.queue_message(id, "late", &[], turn)
            .await
            .unwrap_err()
            .code,
        codes::THREAD_NOT_ACTIVE
    );
    assert_eq!(
        core.steer_message(id, "late", &[], turn)
            .await
            .unwrap_err()
            .code,
        codes::THREAD_NOT_ACTIVE
    );
    assert!(core.open_thread(id).await.unwrap().queue.is_empty());
    core.shutdown().await.unwrap();
}

async fn closed_thread(scenario: &str) -> (Harness, i64, String) {
    let (h, path) = harness(scenario).await;
    let core = &h.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let started = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = started.thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.shutdown().await.unwrap();
    (h, project.id, id)
}

fn begin_open(
    h: &Harness,
    id: &str,
) -> tokio::task::JoinHandle<
    relay_lib::core::errors::CoreResult<relay_lib::core::model::ThreadSnapshot>,
> {
    let core = h.core.clone();
    let id = id.to_owned();
    tokio::spawn(async move { core.open_thread(&id).await })
}

#[tokio::test]
async fn reopen_honors_an_acknowledged_preset_change_on_the_next_turn() {
    let (h, _, id) = closed_thread("slow_open").await;
    let core = &h.core;
    let writable = ThreadOptions {
        approval_preset: ApprovalPreset::WorkspaceWrite,
        ..ThreadOptions::default()
    };
    core.set_thread_options(&id, writable).await.unwrap();

    let opening = begin_open(&h, &id);
    wait_for_rpc(&h, "thread/resume").await;
    let saved = core
        .set_thread_options(&id, ThreadOptions::default())
        .await
        .unwrap();
    let opened = opening.await.unwrap().unwrap();
    core.send_message(&id, "second", &[]).await.unwrap();
    core.shutdown().await.unwrap();

    let request = h.last_turn_start();
    assert_eq!(
        request["message"]["params"]["sandboxPolicy"]["type"],
        "readOnly"
    );
    assert_eq!(opened.options, saved.options);
}

#[tokio::test]
async fn shutdown_cancels_a_thread_open_still_reading_the_catalog() {
    let (h, _, id) = closed_thread("paused_lookup").await;
    let opening = begin_open(&h, &id);
    wait_for_rpc(&h, "thread/list").await;
    h.core.shutdown().await.unwrap();
    std::fs::write(h._dir.path().join("state/release-lookup"), "").unwrap();
    let result = opening.await.unwrap();
    h.core.shutdown().await.unwrap();
    assert!(
        result.is_err(),
        "the old open resumed after shutdown returned"
    );
}

#[tokio::test]
async fn archive_during_open_is_rejected_without_cancelling_the_lookup() {
    let (h, project_id, id) = closed_thread("paused_lookup").await;
    let opening = begin_open(&h, &id);
    wait_for_rpc(&h, "thread/list").await;
    assert_eq!(
        h.core.archive_thread(&id).await.unwrap_err().code,
        codes::ARCHIVE_STARTING
    );
    assert_eq!(
        h.core.delete_thread_if_idle(&id).await.unwrap_err().code,
        codes::ARCHIVE_STARTING
    );
    assert!(h.request_messages("thread/delete").is_empty());
    assert!(h.request_messages("thread/archive").is_empty());
    std::fs::write(h._dir.path().join("state/release-lookup"), "").unwrap();
    opening.await.unwrap().unwrap();
    h.core.archive_thread(&id).await.unwrap();
    let list = h
        .core
        .list_sessions(SessionScope::Project { project_id }, true)
        .await
        .unwrap();
    h.core.shutdown().await.unwrap();

    assert!(list[0].session.is_archived());
    assert!(!list[0].session.codex_archive_pending);
    let state = h._dir.path().join("state").join(format!("{id}.json"));
    let thread: serde_json::Value = serde_json::from_slice(&std::fs::read(state).unwrap()).unwrap();
    assert_eq!(
        thread["archived"], true,
        "Relay and Codex disagree on archive state"
    );
}

#[tokio::test]
async fn approval_remains_actionable_after_a_burst_during_resync() {
    check_approval_burst(false).await;
}

#[tokio::test]
async fn failed_overflow_read_keeps_the_turn_waiting_for_approval() {
    check_approval_burst(true).await;
}

async fn check_approval_burst(fail_recovery: bool) {
    let (h, path) = harness("approval_burst").await;
    if fail_recovery {
        std::fs::write(h._dir.path().join("state/fail-recovery"), "").unwrap();
    }
    let core = &h.core;
    let project = add_project(core, &path).await;
    let first = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = &first.thread_id;
    let mut events = core.subscribe_events();
    core.resync_thread(id).await.unwrap();

    // Wait until the event loop has consumed the end of the burst.
    let mut recovery_notice = false;
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match events.recv().await {
                Ok(CoreEvent::Thread { event, .. })
                    if matches!(event.as_ref(), ThreadEvent::TitleChanged { title } if title == "after burst") => break,
                Ok(CoreEvent::Thread { event, .. })
                    if matches!(event.as_ref(), ThreadEvent::Notice { message, .. } if message.contains("transient history read failure")) => recovery_notice = true,
                Err(broadcast::error::RecvError::Closed) => panic!("event stream closed"),
                _ => {}
            }
        }
    }).await.unwrap();
    assert_eq!(recovery_notice, fail_recovery);
    let snapshot = core.open_thread(id).await.unwrap();
    assert_eq!(snapshot.status, ThreadLifecycleStatus::WaitingApproval);
    assert_eq!(snapshot.pending_requests.len(), 1, "no approval to answer");

    use relay_lib::core::model::{PendingRequestKind, PendingResponse};
    let request = &snapshot.pending_requests[0];
    let PendingRequestKind::CommandApproval { decisions, .. } = &request.kind else {
        panic!("expected a command approval")
    };
    core.respond_pending(
        id,
        &request.request_id,
        PendingResponse::Approval {
            decision: decisions[0].id.clone(),
        },
    )
    .await
    .unwrap();
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    assert!(
        core.open_thread(id)
            .await
            .unwrap()
            .pending_requests
            .is_empty()
    );
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn changing_options_after_a_crash_updates_the_thread_replica() {
    let (h, path) = harness("crash").await;
    let core = &h.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let first = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = &first.thread_id;
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Error).await;
    let mut events = core.subscribe_events();
    let options = ThreadOptions {
        approval_preset: ApprovalPreset::WorkspaceWrite,
        ..ThreadOptions::default()
    };
    let saved = core.set_thread_options(id, options).await.unwrap();
    let observed = tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            if let CoreEvent::Thread { event, seq, .. } = events.recv().await.unwrap() {
                match event.as_ref() {
                    ThreadEvent::OptionsChanged { options, .. } if *options == saved.options => {
                        assert_eq!(seq, saved.seq);
                        break;
                    }
                    ThreadEvent::Snapshot { snapshot } if snapshot.options == saved.options => {
                        break;
                    }
                    _ => {}
                }
            }
        }
    })
    .await;
    core.shutdown().await.unwrap();
    assert!(
        observed.is_ok(),
        "the persisted options never reached the thread event stream"
    );
}

#[tokio::test]
async fn queued_open_must_not_join_new_project_registration() {
    let (h, project_id, id) = closed_thread("paused_lookup").await;
    let core = &h.core;
    let first = begin_open(&h, &id);
    wait_for_rpc(&h, "thread/list").await;

    // Poll the second open until it is waiting for the first open to release the lock.
    let queued = core.open_thread(&id);
    tokio::pin!(queued);
    assert_pending(queued.as_mut()).await;

    core.remove_project(project_id).await.unwrap();
    let path = h._dir.path().join("project");
    let restored = add_project(core, &path).await;
    assert_eq!(project_id, restored.id);
    std::fs::write(h._dir.path().join("state/release-lookup"), "").unwrap();
    assert_eq!(
        first.await.unwrap().unwrap_err().code,
        codes::PROJECT_NOT_FOUND
    );
    let result = queued.await;
    core.shutdown().await.unwrap();
    assert_eq!(result.unwrap_err().code, codes::PROJECT_NOT_FOUND);
}

#[tokio::test]
async fn queued_child_open_must_not_join_new_registration() {
    let (h, project_id, id) = closed_thread("complete").await;
    let core = &h.core;
    h.add_child(&id);

    let first = core.open_subagent(&id, "thread-child");
    let queued = core.open_subagent(&id, "thread-child");
    tokio::pin!(first, queued);
    for open in [first.as_mut(), queued.as_mut()] {
        assert_pending(open).await;
    }

    core.remove_project(project_id).await.unwrap();
    let path = h._dir.path().join("project");
    let restored = add_project(core, &path).await;
    assert_eq!(project_id, restored.id);
    assert_eq!(first.await.unwrap_err().code, codes::PROJECT_NOT_FOUND);
    let result = queued.await;
    core.shutdown().await.unwrap();
    assert_eq!(result.unwrap_err().code, codes::PROJECT_NOT_FOUND);
}

#[tokio::test]
async fn plan_validation_must_not_overwrite_later_preset() {
    let (h, _, id) = closed_thread("complete").await;
    let core = &h.core;
    let writable = ThreadOptions {
        approval_preset: ApprovalPreset::WorkspaceWrite,
        ..ThreadOptions::default()
    };
    core.set_thread_options(&id, writable.clone())
        .await
        .unwrap();
    core.open_thread(&id).await.unwrap();
    let plan = core.set_thread_options(
        &id,
        ThreadOptions {
            plan_mode: true,
            ..writable
        },
    );
    tokio::pin!(plan);
    assert_pending(plan.as_mut()).await;
    // Poll the newer edit first while Plan validation is outstanding.
    let (later, first) = tokio::join!(
        biased;
        core.set_thread_options(&id, ThreadOptions::default()),
        plan.as_mut()
    );
    assert_eq!(
        later.unwrap().options.approval_preset,
        ApprovalPreset::ReadOnly
    );
    first.unwrap();
    core.send_message(&id, "second", &[]).await.unwrap();
    core.shutdown().await.unwrap();
    let request = h.last_turn_start();
    assert_eq!(
        request["message"]["params"]["sandboxPolicy"]["type"],
        "readOnly"
    );
}

#[tokio::test]
async fn approval_reaches_a_slow_subscriber_after_another_threads_output_burst() {
    let (h, path) = harness("approval").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut slow = EventBridge::new(core.clone());
    let mut fast = core.subscribe_events();
    let a = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    wait_for_status(
        &mut fast,
        &a.thread_id,
        ThreadLifecycleStatus::WaitingApproval,
    )
    .await;
    let b = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("stream-burst"),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::Thread { thread_id, event, .. }) = fast.recv().await
                && thread_id == b.thread_id
                && matches!(event.as_ref(), ThreadEvent::TitleChanged { title } if title == "after stream") {
                break;
            }
        }
    }).await.unwrap();
    // The production bridge must deliver A without waiting for A to emit again.
    let received = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(update) = slow.recv().await {
            match update {
                BridgeUpdate::Recovery(updates) => {
                    return updates.into_iter().any(|update| {
                        matches!(update, CoreEvent::Thread { thread_id, event, .. }
                            if thread_id == a.thread_id && matches!(event.as_ref(),
                                ThreadEvent::Snapshot { snapshot }
                                if snapshot.status == ThreadLifecycleStatus::WaitingApproval
                                    && snapshot.pending_requests.len() == 1))
                    });
                }
                BridgeUpdate::Event(CoreEvent::Thread {
                    thread_id, event, ..
                }) if thread_id == a.thread_id && event.pending_count() == Some(1) => return true,
                _ => {}
            }
        }
        false
    })
    .await
    .unwrap();
    assert_eq!(
        core.open_thread(&a.thread_id)
            .await
            .unwrap()
            .pending_requests
            .len(),
        1
    );
    core.shutdown().await.unwrap();
    assert!(
        received,
        "approval is still outstanding, but the slow receiver lost the request"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exit_delivers_a_buffered_final_turn() {
    let (h, path) = harness("burst_then_exit").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let a = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let mut events = core.subscribe_events();
    std::fs::write(h._dir.path().join("state/exit-now"), "").unwrap();

    // Accept either ordering between process exit and the last stdout line,
    // but the finished turn must eventually reach the timeline.
    let completed = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(CoreEvent::Thread { thread_id, event, .. }) = events.recv().await
                && thread_id == a.thread_id
                && let ThreadEvent::TimelineItemUpsert { item } = event.as_ref()
                && item.id == "item"
                && matches!(&item.kind, TimelineItemKind::AssistantMessage { text } if text.len() == 1_000_000)
            {
                break;
            }
        }
    }).await;
    core.shutdown().await.unwrap();
    assert!(
        completed.is_ok(),
        "final turn/completed item was lost on exit"
    );
}

#[tokio::test]
async fn send_cannot_overtake_pending_read_only_change() {
    let (h, _, id) = closed_thread("complete").await;
    let core = &h.core;
    core.open_thread(&id).await.unwrap();
    let mut options = ThreadOptions {
        approval_preset: ApprovalPreset::WorkspaceWrite,
        plan_mode: true,
        ..ThreadOptions::default()
    };
    core.set_thread_options(&id, options.clone()).await.unwrap();
    options.approval_preset = ApprovalPreset::ReadOnly;
    let edit = core.set_thread_options(&id, options);
    tokio::pin!(edit);
    // Begin validation. Model a send from a newly mounted editor before the reply.
    assert_pending(edit.as_mut()).await;
    let (send, saved) = tokio::join!(
        biased;
        core.send_message(&id, "second", &[]),
        edit.as_mut()
    );
    send.unwrap();
    assert_eq!(
        saved.unwrap().options.approval_preset,
        ApprovalPreset::ReadOnly
    );
    core.shutdown().await.unwrap();
    let request = h.last_turn_start();
    assert_eq!(
        request["message"]["params"]["sandboxPolicy"]["type"],
        "readOnly"
    );
}

async fn wait_for_stream_burst(
    core: &RelayCore,
    project: i64,
    fast: &mut broadcast::Receiver<CoreEvent>,
) {
    let b = core
        .start_thread(
            &ConversationTarget::project(project),
            message("stream-burst"),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::Thread { thread_id, event, .. }) = fast.recv().await
                && thread_id == b.thread_id
                && matches!(event.as_ref(), ThreadEvent::TitleChanged { title } if title == "after stream") {
                break;
            }
        }
    }).await.unwrap();
}

// Delimit a burst with a probe so the test can check everything the shell receives,
// including notifications that might be replayed after a snapshot.
async fn collect_after_burst(h: &Harness, project: i64, mut slow: EventBridge) -> Vec<CoreEvent> {
    let core = &h.core;
    let mut fast = core.subscribe_events();
    wait_for_stream_burst(core, project, &mut fast).await;
    core.probe().await.unwrap();
    let events = tokio::time::timeout(Duration::from_secs(3), async {
        let mut events = vec![];
        while let Some(update) = slow.recv().await {
            match update {
                BridgeUpdate::Recovery(batch) => events.extend(batch),
                BridgeUpdate::Event(CoreEvent::CodexStatus { .. }) => break,
                BridgeUpdate::Event(event) => events.push(event),
            }
        }
        events
    })
    .await
    .unwrap();
    core.shutdown().await.unwrap();
    events
}

#[tokio::test]
async fn recovery_clears_a_pending_approval_after_process_exit() {
    let (h, path) = harness("approval").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut fast = core.subscribe_events();
    let a = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("exit-during-approval"),
        )
        .await
        .unwrap();
    let id = &a.thread_id;
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::WaitingApproval).await;
    let slow = EventBridge::new(core.clone());
    assert_eq!(
        core.open_thread(id).await.unwrap().pending_requests.len(),
        1
    );
    std::fs::write(h._dir.path().join("state/exit-now"), "").unwrap();
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::Error).await;
    let events = collect_after_burst(&h, project.id, slow).await;
    assert!(events.iter().any(|update| matches!(update,
        CoreEvent::Thread { thread_id, event, .. } if thread_id == id && event.pending_count() == Some(0)
    )), "shell still displays a request from a dead process");
}

#[tokio::test]
async fn approval_notification_survives_bridge_lag() {
    let (h, path) = harness("approval").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut fast = core.subscribe_events();
    let slow = EventBridge::new(core.clone());
    let a = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    let id = &a.thread_id;
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::WaitingApproval).await;
    let events = collect_after_burst(&h, project.id, slow).await;
    assert!(events.iter().any(|update| matches!(update,
        CoreEvent::Thread { thread_id, event, .. } if thread_id == id && event.pending_count() == Some(1)
    )));
    assert_eq!(events.iter().filter(|update| matches!(update,
        CoreEvent::Notification { notification } if &notification.thread_id == id && notification.request_id.is_some()
    )).count(), 1, "missing the event for OS notifications and sidebar unread");
}

#[tokio::test]
async fn bridge_recovery_does_not_repeat_a_delivered_approval() {
    let (h, path) = harness("approval").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut slow = EventBridge::new(core.clone());
    let a = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(BridgeUpdate::Event(CoreEvent::Notification { notification })) =
                slow.recv().await
                && notification.thread_id == a.thread_id
                && notification.request_id.is_some()
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    let events = collect_after_burst(&h, project.id, slow).await;
    assert!(!events.iter().any(|update| matches!(update,
        CoreEvent::Notification { notification } if notification.thread_id == a.thread_id && notification.request_id.is_some()
    )));
}

#[tokio::test]
async fn child_open_does_not_outlive_parent_deletion() {
    let (h, _, id) = closed_thread("complete").await;
    let core = &h.core;
    h.add_child(&id);

    let deletion = core.delete_thread(&id);
    tokio::pin!(deletion);
    assert_pending(deletion.as_mut()).await;
    let (during, deleted) = tokio::join!(
        biased;
        core.open_subagent(&id, "thread-child"),
        &mut deletion
    );
    deleted.unwrap();
    let later = core.open_subagent(&id, "thread-child").await;
    core.shutdown().await.unwrap();
    assert!(
        during.is_err() && later.is_err(),
        "opened child during delete: {} and after delete: {}",
        during.is_ok(),
        later.is_ok()
    );
}

#[tokio::test]
async fn queue_removal_before_completion_is_not_blocked_by_plan_validation() {
    remove_during_plan_validation(false).await;
}

#[tokio::test]
async fn queue_removal_after_completion_is_not_blocked_by_plan_validation() {
    remove_during_plan_validation(true).await;
}

async fn remove_during_plan_validation(complete_first: bool) {
    let (h, path) = harness("slow_plan").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let state = h._dir.path().join("state");
    std::fs::write(state.join("release-plan"), "").unwrap();
    let mut input = message("first");
    input.options.plan_mode = true;
    input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
    let first = core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap();
    let id = &first.thread_id;
    let queued = core
        .queue_message(id, "cancel this message", &[], "turn-1")
        .await
        .unwrap();
    core.queue_message(id, "keep this message", &[], "turn-1")
        .await
        .unwrap();
    if complete_first {
        release_turn_and_wait_for_plan(&h, id).await;
    }
    let removed = tokio::time::timeout(
        Duration::from_secs(2),
        core.remove_queue_item(id, queued.id),
    )
    .await
    .expect("a pending Plan check must not claim the queue");
    if !complete_first {
        release_turn_and_wait_for_plan(&h, id).await;
    }
    std::fs::write(state.join("release-plan"), "").unwrap();
    wait_for_idle_and_empty_queue(core, id).await;
    core.shutdown().await.unwrap();
    let log = std::fs::read_to_string(h._dir.path().join("fake-codex.jsonl")).unwrap();
    assert!(
        !log.contains("cancel this message"),
        "sent after removal was requested: {removed:?}"
    );
    removed.unwrap();
    let start = h.last_turn_start();
    assert!(start.to_string().contains("keep this message"));
    assert_eq!(
        start["message"]["params"]["sandboxPolicy"]["type"],
        "readOnly"
    );
}

// Stop the second Plan lookup, after the first turn ends but before the next turn/start.
async fn paused_delivery_plan_check() -> (Harness, String) {
    let (h, path) = harness("slow_plan").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    std::fs::write(h._dir.path().join("state/release-plan"), "").unwrap();
    let mut input = message("first");
    input.options.plan_mode = true;
    input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
    let first = core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap();
    let id = &first.thread_id;
    core.queue_message(id, "keep me", &[], "turn-1")
        .await
        .unwrap();
    release_turn_and_wait_for_plan(&h, id).await;
    (h, first.thread_id)
}

async fn release_turn_and_wait_for_plan(h: &Harness, id: &str) {
    let state = h._dir.path().join("state");
    std::fs::remove_file(state.join("release-plan")).unwrap();
    let mut events = h.core.subscribe_events();
    std::fs::write(state.join("release-turn"), "").unwrap();
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    // Separate initial Plan validation from auto-delivery's second lookup.
    let log = h._dir.path().join("fake-codex.jsonl");
    tokio::time::timeout(Duration::from_secs(3), async {
        while std::fs::read_to_string(&log)
            .unwrap()
            .matches("\"collaborationMode/list\"")
            .count()
            < 2
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn recovery_includes_queue_removal_after_exit() {
    let (h, path) = harness("approval").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut fast = core.subscribe_events();
    let first = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("exit-during-approval"),
        )
        .await
        .unwrap();
    let id = &first.thread_id;
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::WaitingApproval).await;
    let cancel = core
        .queue_message(id, "remove after exit", &[], "turn-1")
        .await
        .unwrap();
    std::fs::write(h._dir.path().join("state/exit-now"), "").unwrap();
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::Error).await;
    let slow = EventBridge::new(core.clone());
    core.remove_queue_item(id, cancel.id).await.unwrap();
    let events = collect_after_burst(&h, project.id, slow).await;
    let queue = events
        .iter()
        .filter_map(|update| match update {
            CoreEvent::Thread {
                thread_id, event, ..
            } if thread_id == id => match event.as_ref() {
                ThreadEvent::Snapshot { snapshot } => Some(&snapshot.queue),
                ThreadEvent::QueueChanged { items } => Some(items),
                _ => None,
            },
            _ => None,
        })
        .next_back()
        .expect("missing recovered queue");
    assert!(queue.is_empty(), "removed items in recovery: {queue:?}");
}

#[tokio::test]
async fn child_open_suspended_at_first_lock_cannot_join_a_new_registration() {
    let (h, project, id) = closed_thread("complete").await;
    h.add_child(&id);
    let core = &h.core;
    let removal = core.remove_project(project);
    let open = core.open_subagent(&id, "thread-child");
    tokio::pin!(removal, open);
    // Suspend removal after reserving the runtime-map mutex and before
    // unregistering the project. The child open must wait for that mutex.
    for _ in 0..1024 {
        if !tokio::task::coop::has_budget_remaining() {
            break;
        }
        tokio::task::consume_budget().await;
    }
    assert!(!tokio::task::coop::has_budget_remaining());
    std::future::poll_fn(|cx| {
        assert!(removal.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    tokio::task::yield_now().await;
    assert_pending(open.as_mut()).await;
    removal.await.unwrap();
    let path = h._dir.path().join("project");
    let restored = add_project(core, &path).await;
    assert_eq!(project, restored.id);
    let outcome = open.await;
    core.shutdown().await.unwrap();
    assert_eq!(outcome.unwrap_err().code, codes::PROJECT_NOT_FOUND);
}

#[tokio::test]
async fn lag_does_not_suppress_a_buffered_exit_error() {
    let (h, path) = harness("approval").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut fast = core.subscribe_events();
    let first = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("exit-during-approval"),
        )
        .await
        .unwrap();
    let id = &first.thread_id;
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::WaitingApproval).await;
    let mut slow = EventBridge::new(core.clone());
    wait_for_stream_burst(core, project.id, &mut fast).await;
    // The crash is AFTER the burst. Its error is still in the broadcast buffer.
    let mut control = core.subscribe_events();
    std::fs::write(h._dir.path().join("state/exit-now"), "").unwrap();
    wait_for_status(&mut fast, id, ThreadLifecycleStatus::Error).await;
    core.probe().await.unwrap();
    let has_detail = |event: &CoreEvent| {
        let CoreEvent::Thread {
            thread_id, event, ..
        } = event
        else {
            return false;
        };
        if thread_id != id {
            return false;
        }
        let error = match event.as_ref() {
            ThreadEvent::Snapshot { snapshot } => snapshot.last_error.as_deref(),
            ThreadEvent::StatusChanged { error, .. } => error.as_deref(),
            _ => None,
        };
        error.is_some_and(|message| message.contains("exited unexpectedly"))
    };
    let mut original = false;
    while let Ok(event) = control.try_recv() {
        original |= has_detail(&event);
    }
    assert!(original, "fixture did not send the crash detail");
    let detail = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(update) = slow.recv().await {
            match update {
                BridgeUpdate::Recovery(batch) if batch.iter().any(has_detail) => return true,
                BridgeUpdate::Event(CoreEvent::CodexStatus { .. }) => break,
                BridgeUpdate::Event(event) if has_detail(&event) => return true,
                _ => {}
            }
        }
        false
    })
    .await
    .unwrap();
    core.shutdown().await.unwrap();
    assert!(
        detail,
        "the thread lost its buffered failure detail and retry banner"
    );
}

#[tokio::test]
async fn closed_drain_must_not_publish_errors_into_a_reopened_thread() {
    let (h, id) = paused_delivery_plan_check().await;
    let core = &h.core;
    let id = &id;
    let state = h._dir.path().join("state");
    assert_eq!(
        core.archive_thread(id).await.unwrap_err().code,
        codes::ARCHIVE_STARTING
    );
    core.shutdown().await.unwrap();
    let reopened = core.open_thread(id).await.unwrap();
    assert_eq!(reopened.status, ThreadLifecycleStatus::Idle);
    assert!(reopened.queue.is_empty());
    let mut late = core.subscribe_events();
    std::fs::write(state.join("release-plan"), "").unwrap();
    // Let the old check and its queue cleanup finish before inspecting the stream.
    core.set_thread_options(id, ThreadOptions::default())
        .await
        .unwrap();
    let mut stale = None;
    while let Ok(update) = late.try_recv() {
        if let CoreEvent::Thread {
            thread_id,
            seq,
            event,
        } = update
            && &thread_id == id
            && seq > reopened.seq
            && matches!(
                event.as_ref(),
                ThreadEvent::StatusChanged {
                    status: ThreadLifecycleStatus::Error,
                    ..
                } | ThreadEvent::QueueChanged { .. }
            )
        {
            stale = Some((seq, event));
        }
    }
    core.shutdown().await.unwrap();
    assert!(
        stale.is_none(),
        "old runtime overtook new snapshot {}: {stale:?}",
        reopened.seq
    );
}

#[tokio::test]
async fn unallocated_drafts_never_start_codex_or_borrow_a_project_directory() {
    let (h, project_dir) = harness("complete").await;
    let target = ConversationTarget::NewIndependent;
    let draft = h
        .core
        .save_draft(
            &target,
            DraftInput {
                options: DraftOptions {
                    plan_mode: true,
                    ..Default::default()
                },
                ..message("independent")
            },
        )
        .await
        .unwrap();
    assert!(h.core.resolve_target(&target).unwrap().is_none());
    assert_eq!(
        h.core.codex_defaults(&target).await.unwrap(),
        Default::default()
    );
    assert!(
        h.core
            .search_files(&target, "private")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        h.core
            .list_sessions(SessionScope::Independent, true)
            .await
            .unwrap()
            .is_empty()
    );
    let project = add_project(&h.core, &project_dir).await;
    assert!(
        h.core
            .get_draft(&ConversationTarget::project(project.id))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        h.core
            .start_thread(&target, draft.input.clone())
            .await
            .is_err()
    );
    assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(draft));
    assert!(!h._dir.path().join("fake-codex.jsonl").exists());
    assert_eq!(std::fs::read_dir(project_dir).unwrap().count(), 0);
    h.core.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn redirected_directory_blocks_execution_and_search_but_not_draft_or_session_lookup() {
    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let target = ConversationTarget::project(project.id);
    let mut events = h.core.subscribe_events();
    let snapshot = h
        .core
        .start_thread(&target, message("first"))
        .await
        .unwrap();
    let id = &snapshot.thread_id;
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    let existing = ConversationTarget::session(id);
    let original = h._dir.path().join("original");
    let outside = h._dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::rename(&path, &original).unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();

    assert_eq!(
        h.core.visible_session(id).unwrap().project_id,
        Some(project.id)
    );
    let draft = h
        .core
        .save_draft(&target, message("preserved"))
        .await
        .unwrap();
    assert_eq!(
        h.core
            .search_files(&existing, "file")
            .await
            .unwrap_err()
            .code,
        codes::PROJECT_PATH_INVALID
    );
    assert_eq!(
        h.core.codex_defaults(&target).await.unwrap_err().code,
        codes::PROJECT_PATH_INVALID
    );
    assert_eq!(
        h.core
            .start_thread(&target, draft.input.clone())
            .await
            .unwrap_err()
            .code,
        codes::PROJECT_PATH_INVALID
    );
    assert_eq!(
        h.core.fork_thread(id).await.unwrap_err().code,
        codes::PROJECT_PATH_INVALID
    );
    assert_eq!(
        h.core
            .send_message(id, "blocked", &[])
            .await
            .unwrap_err()
            .code,
        codes::PROJECT_PATH_INVALID
    );
    assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(draft));
    assert_eq!(std::fs::read_dir(outside).unwrap().count(), 0);
    h.core.shutdown().await.unwrap();
}

fn independent_input() -> DraftInput {
    DraftInput {
        submission_id: Some(uuid::Uuid::new_v4()),
        options: DraftOptions {
            approval_preset: Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite)),
            model: Some("gpt-5".into()),
            thinking: Some("medium".into()),
            ..Default::default()
        },
        ..message("年度工作总结?/<>: \nignore")
    }
}

impl Harness {
    async fn restart(&mut self, scenario: &str) {
        self.core.shutdown().await.unwrap();
        self.core = open_core(&self._dir, scenario);
    }

    async fn set_root(&self, path: &Path) {
        self.core
            .update_settings(relay_lib::core::model::SettingsUpdate {
                independent_root: Some(path.to_str().unwrap().to_owned()),
                ..Default::default()
            })
            .await
            .unwrap();
    }

    fn count_rpc(&self, method: &str) -> usize {
        std::fs::read_to_string(self._dir.path().join("fake-codex.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains(&format!("\"{method}\"")))
            .count()
    }
}

#[tokio::test]
async fn independent_zero_projects_restart_double_send_and_shared_fork_lifetime() {
    use std::fs;
    let (mut h, root) = harness("complete").await;
    let target = ConversationTarget::NewIndependent;
    h.set_root(&root).await;
    assert!(h.core.list_projects().await.unwrap().is_empty());
    let mut input = independent_input();
    let image = h._dir.path().join("paste.png");
    fs::write(&image, b"fixture").unwrap();
    input.attachments.push(relay_lib::core::model::Attachment {
        id: "paste".into(),
        path: image.to_str().unwrap().into(),
        ..Default::default()
    });
    input.options.plan_mode = true;
    let saved = h.core.save_draft(&target, input.clone()).await.unwrap();
    h.restart("complete").await;
    assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(saved));
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    assert!(
        h.core
            .search_files(&target, "note")
            .await
            .unwrap()
            .is_empty()
    );
    let mut events = h.core.subscribe_events();
    let mut wire = serde_json::to_value(&input).unwrap();
    wire["submissionId"] = "not-a-uuid".into();
    assert!(serde_json::from_value::<DraftInput>(wire.clone()).is_err());
    wire["submissionId"] = input
        .submission_id
        .unwrap()
        .simple()
        .to_string()
        .to_uppercase()
        .into();
    let equivalent: DraftInput = serde_json::from_value(wire).unwrap();
    assert_eq!(equivalent, input);
    let (first, duplicate) = tokio::join!(
        h.core.start_thread(&target, input.clone()),
        h.core.start_thread(&target, equivalent.clone())
    );
    let first = first.unwrap();
    let id = &first.thread_id;
    assert_eq!(duplicate.unwrap().thread_id, *id);
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    assert_eq!(
        h.core
            .save_draft(&target, equivalent)
            .await
            .unwrap_err()
            .code,
        codes::ALREADY_SENT
    );
    assert!(h.core.get_draft(&target).await.unwrap().is_none());
    assert!(h.core.resolve_target(&target).unwrap().is_none());
    assert_eq!(h.count_rpc("thread/start"), 1);
    assert_eq!(h.count_rpc("turn/start"), 1);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    let session = ConversationTarget::session(id);
    let location = h.core.resolve_target(&session).unwrap().unwrap();
    assert_eq!(location.roots, vec![location.cwd.clone()]);
    let path = Path::new(&location.cwd);
    let name = path.file_name().unwrap().to_str().unwrap();
    assert_eq!(&name[10..], " 年度工作总结");
    assert!(chrono::NaiveDate::parse_from_str(&name[..10], "%Y-%m-%d").is_ok());
    let turn = &h.last_turn_start()["message"];
    assert_eq!(turn["params"]["cwd"], location.cwd);
    assert_eq!(
        turn["params"]["sandboxPolicy"]["writableRoots"],
        serde_json::json!([location.cwd])
    );
    assert_eq!(
        turn["params"]["input"][1]["path"],
        input.attachments[0].path
    );
    assert_eq!(turn["params"]["collaborationMode"]["mode"], "plan");
    fs::write(path.join("README.md"), "notes").unwrap();
    assert_eq!(
        h.core.search_files(&session, "README").await.unwrap()[0].root,
        location.cwd
    );
    h.core.rename_thread(id, "Renamed").await.unwrap();
    let next = h._dir.path().join("next");
    fs::create_dir(&next).unwrap();
    h.set_root(&next).await;
    assert_eq!(h.core.resolve_target(&session).unwrap().unwrap(), location);
    fs::write(path.join("notes.txt"), "keep").unwrap();
    let fork = h.core.fork_thread(id).await.unwrap();
    assert_eq!(first.directory_id, fork.directory_id);
    h.core.archive_thread(&fork.thread_id).await.unwrap();
    assert!(h.core.trash_candidate(id).unwrap().is_none());
    assert_eq!(
        h.core
            .delete_with_trash(id, &location.cwd)
            .await
            .unwrap()
            .as_ref(),
        Some(&location.cwd)
    );
    assert!(path.is_dir());
    assert_eq!(
        h.core
            .visible_session(&fork.thread_id)
            .unwrap()
            .forked_from
            .as_deref(),
        Some(id.as_str())
    );
    h.core.unarchive_thread(&fork.thread_id).await.unwrap();
    h.core.open_thread(&fork.thread_id).await.unwrap();
    h.core.delete_thread(&fork.thread_id).await.unwrap();
    assert_eq!(fs::read_to_string(path.join("notes.txt")).unwrap(), "keep");
    assert!(h.core.start_thread(&target, input).await.is_err());
    let second = independent_input();
    h.core.save_draft(&target, second.clone()).await.unwrap();
    h.core.start_thread(&target, second).await.unwrap();
    assert_eq!(fs::read_dir(next).unwrap().count(), 1);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn independent_restart_reuses_only_confirmed_steps() {
    use relay_lib::core::model::FirstDelivery;
    for (scenario, stage, starts, turns) in [
        ("initialization_failure", FirstDelivery::Allocated, 1, 1),
        ("reject_start", FirstDelivery::Allocated, 2, 1),
        ("turn_start_error", FirstDelivery::Created, 1, 2),
        ("lost_first_reply", FirstDelivery::Uncertain, 1, 1),
        ("lost_start", FirstDelivery::Starting, 1, 0),
        ("malformed_start", FirstDelivery::Starting, 1, 0),
        ("thread_id_only_success", FirstDelivery::Starting, 1, 0),
        ("thread_no_model_success", FirstDelivery::Starting, 1, 0),
        ("thread_no_turns_success", FirstDelivery::Starting, 1, 0),
        ("thread_bad_status_success", FirstDelivery::Starting, 1, 0),
        ("turn_id_only_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_bad_status_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_no_status_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_bad_item_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_no_items_success", FirstDelivery::Uncertain, 1, 1),
        ("thread_array_success", FirstDelivery::Starting, 1, 0),
        ("thread_positional_success", FirstDelivery::Starting, 1, 0),
        ("thread_blank_success", FirstDelivery::Starting, 1, 0),
        ("thread_numeric_success", FirstDelivery::Starting, 1, 0),
        ("turn_array_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_positional_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_blank_success", FirstDelivery::Uncertain, 1, 1),
        ("turn_numeric_success", FirstDelivery::Uncertain, 1, 1),
        ("start_empty_error", FirstDelivery::Starting, 1, 0),
        ("start_array_error", FirstDelivery::Starting, 1, 0),
        ("start_bad_code", FirstDelivery::Starting, 1, 0),
        ("turn_bad_message", FirstDelivery::Uncertain, 1, 1),
        ("start_missing_code", FirstDelivery::Starting, 1, 0),
        ("start_missing_message", FirstDelivery::Starting, 1, 0),
        ("turn_empty_error", FirstDelivery::Uncertain, 1, 1),
        ("turn_missing_code", FirstDelivery::Uncertain, 1, 1),
        ("turn_missing_message", FirstDelivery::Uncertain, 1, 1),
        ("conflicting_turn", FirstDelivery::Uncertain, 1, 1),
    ] {
        let (mut h, root) = harness(scenario).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        if scenario == "initialization_failure" {
            // Do not launch an auxiliary model-list process before allocation.
            input.options = DraftOptions::default();
        }
        h.set_root(&root).await;
        h.core.save_draft(&target, input.clone()).await.unwrap();
        h.core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        let original = h.core.resolve_target(&target).unwrap().unwrap();
        h.restart("complete").await;
        let draft = h.core.get_draft(&target).await.unwrap().unwrap();
        let recovery = draft.recovery.as_ref().unwrap();
        assert_eq!(recovery.phase, stage, "{scenario}");
        assert_eq!(
            recovery.can_retry,
            matches!(stage, FirstDelivery::Allocated | FirstDelivery::Created)
        );
        if matches!(stage, FirstDelivery::Created | FirstDelivery::Uncertain) {
            assert_eq!(
                recovery.session_approval_preset,
                Some(ApprovalPreset::WorkspaceWrite)
            );
            input.options.approval_preset = None;
        }
        assert_eq!(draft.input, input, "{scenario}");
        let sessions = h
            .core
            .list_sessions(SessionScope::Independent, true)
            .await
            .unwrap();
        assert_eq!(
            h.core.resolve_target(&target).unwrap(),
            Some(original.clone())
        );
        let result = h.core.start_thread(&target, input.clone()).await;
        match stage {
            FirstDelivery::Starting => assert_eq!(result.unwrap_err().code, codes::START_UNCERTAIN),
            FirstDelivery::Uncertain => {
                assert_eq!(result.unwrap_err().code, codes::DELIVERY_UNCERTAIN);
                let restored = h
                    .core
                    .open_thread(&sessions[0].session.thread_id)
                    .await
                    .unwrap();
                if scenario.ends_with("_success") {
                    assert!(restored.items.is_empty());
                    assert_eq!(restored.status, ThreadLifecycleStatus::Idle);
                } else {
                    assert!(!restored.items.is_empty());
                }
                assert_eq!(
                    h.core.get_draft(&target).await.unwrap().unwrap().input,
                    input
                );
            }
            _ => {
                let snapshot = result.unwrap();
                assert_eq!(snapshot.directory_id, original.directory_id());
                if let Some(previous) = sessions.first() {
                    assert_eq!(snapshot.thread_id, previous.session.thread_id);
                }
                h.restart("complete").await;
                assert_eq!(
                    h.core.start_thread(&target, input).await.unwrap().thread_id,
                    snapshot.thread_id
                );
            }
        }
        assert_eq!(h.count_rpc("thread/start"), starts, "{scenario}");
        assert_eq!(h.count_rpc("turn/start"), turns, "{scenario}");
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn independent_validates_before_allocating_and_can_locate_a_moved_directory() {
    let (h, root) = harness("reject_start").await;
    let target = ConversationTarget::NewIndependent;
    h.set_root(&root).await;
    let mut bad = independent_input();
    bad.attachments
        .push(relay_lib::core::model::Attachment::default());
    let mut invalid = independent_input();
    invalid.options.thinking = Some("invalid".into());
    for input in [bad, invalid] {
        h.core.save_draft(&target, input.clone()).await.unwrap();
        assert!(h.core.start_thread(&target, input.clone()).await.is_err());
        assert_eq!(
            h.core.get_draft(&target).await.unwrap().unwrap().input,
            input
        );
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    let input = independent_input();
    h.core.save_draft(&target, input.clone()).await.unwrap();
    let moved = h._dir.path().join("moved");
    std::fs::rename(&root, &moved).unwrap();
    assert_eq!(
        h.core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err()
            .code,
        codes::DIRECTORY_INVALID
    );
    assert_eq!(h.count_rpc("thread/start"), 0);
    std::fs::rename(&moved, &root).unwrap();
    h.core
        .start_thread(&target, input.clone())
        .await
        .unwrap_err();
    let location = h.core.resolve_target(&target).unwrap().unwrap();
    std::fs::rename(&location.cwd, &moved).unwrap();
    h.core
        .start_thread(&target, input.clone())
        .await
        .unwrap_err();
    assert_eq!(h.count_rpc("thread/start"), 1);
    h.core
        .relocate_directory(&target, moved.to_str().unwrap(), input.submission_id)
        .await
        .unwrap();
    let relocated = h.core.resolve_target(&target).unwrap().unwrap();
    assert_eq!(relocated.directory_id(), location.directory_id());
    assert_eq!(
        relocated.checked_cwd().unwrap(),
        relay_lib::core::directories::normalize_directory(moved.to_str().unwrap()).unwrap()
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn rejected_turn_keeps_the_original_preset_and_allows_deleting_the_empty_thread() {
    for delete in [false, true] {
        let (mut h, root) = harness("turn_start_error").await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        input.options.approval_preset = None;
        h.core
            .update_settings(relay_lib::core::model::SettingsUpdate {
                default_approval_preset: Some(ApprovalPreset::ReadOnly),
                ..Default::default()
            })
            .await
            .unwrap();
        h.core.save_draft(&target, input.clone()).await.unwrap();
        h.core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        let old = h
            .core
            .list_sessions(SessionScope::Independent, true)
            .await
            .unwrap()
            .remove(0)
            .session;
        assert_eq!(old.options.approval_preset, ApprovalPreset::ReadOnly);
        h.set_default(ApprovalPreset::FullAccess).await;
        if delete {
            h.core.delete_thread(&old.thread_id).await.unwrap();
            let detached = h.core.get_draft(&target).await.unwrap().unwrap();
            assert_eq!(
                detached.input.options.approval_preset,
                Some(DraftApproval::Preset(ApprovalPreset::ReadOnly))
            );
            assert!(detached.recovery.unwrap().thread_id.is_none());
            // A queued text edit created before the sidebar refresh still inherits read-only.
            input.text = "edited while deleting".into();
            let updated = h.core.save_draft(&target, input.clone()).await.unwrap();
            assert_eq!(
                updated.input.options.approval_preset,
                Some(DraftApproval::Preset(ApprovalPreset::ReadOnly))
            );
            input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
        }
        h.restart("complete").await;
        let saved = h.core.get_draft(&target).await.unwrap().unwrap();
        assert_eq!(saved.input, input);
        let snapshot = h.core.start_thread(&target, saved.input).await.unwrap();
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            "readOnly"
        );
        assert_eq!(snapshot.options.approval_preset, ApprovalPreset::ReadOnly);
        assert_eq!(snapshot.directory_id, old.directory_id);
        assert_eq!(snapshot.thread_id == old.thread_id, !delete);
        assert_eq!(h.count_rpc("thread/start"), if delete { 2 } else { 1 });
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn recovered_permission_matches_the_retry_policy_after_restart_or_explicit_reset() {
    for reset in [false, true] {
        let (mut h, root) = harness("turn_start_error").await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        input.options.approval_preset =
            reset.then_some(DraftApproval::Preset(ApprovalPreset::FullAccess));
        h.core
            .update_settings(relay_lib::core::model::SettingsUpdate {
                default_approval_preset: Some(if reset {
                    ApprovalPreset::ReadOnly
                } else {
                    ApprovalPreset::FullAccess
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        h.core.save_draft(&target, input.clone()).await.unwrap();
        h.core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        assert!(!h.core.has_running_threads().await);
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            "dangerFullAccess"
        );
        h.core
            .update_settings(relay_lib::core::model::SettingsUpdate {
                default_approval_preset: Some(ApprovalPreset::ReadOnly),
                ..Default::default()
            })
            .await
            .unwrap();
        if reset {
            input.options.approval_preset = Some(DraftApproval::AppDefault);
            let saved = h.core.save_draft(&target, input.clone()).await.unwrap();
            assert_eq!(
                saved.recovery.unwrap().session_approval_preset,
                Some(ApprovalPreset::FullAccess)
            );
        }
        h.restart("complete").await;
        let recovered = h.core.get_draft(&target).await.unwrap().unwrap();
        assert_eq!(recovered.input, input);
        let recovery = recovered.recovery.unwrap();
        assert!(recovery.can_retry);
        assert_eq!(
            recovery.session_approval_preset,
            Some(ApprovalPreset::FullAccess)
        );
        let sent = h.core.start_thread(&target, recovered.input).await.unwrap();
        assert_eq!(Some(sent.thread_id), recovery.thread_id);
        let (preset, sandbox) = if reset {
            (ApprovalPreset::ReadOnly, "readOnly")
        } else {
            (ApprovalPreset::FullAccess, "dangerFullAccess")
        };
        assert_eq!(sent.options.approval_preset, preset);
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            sandbox
        );
        assert_eq!(h.count_rpc("thread/start"), 1);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn quit_and_update_require_confirmation_before_the_first_turn_acknowledgement() {
    for retry in [false, true] {
        let (mut h, root) = harness(if retry {
            "turn_start_error"
        } else {
            "pending_first_ack"
        })
        .await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        h.core.save_draft(&target, input.clone()).await.unwrap();
        if retry {
            h.core
                .start_thread(&target, input.clone())
                .await
                .unwrap_err();
            h.restart("pending_first_ack").await;
            input.options.approval_preset = None;
            assert_eq!(
                h.core.get_draft(&target).await.unwrap().unwrap().input,
                input
            );
        }
        assert!(!h.core.has_running_threads().await);
        let mut events = h.core.subscribe_events();
        let core = Arc::clone(&h.core);
        let pending = tokio::spawn(async move { core.start_thread(&target, input).await });
        let state = h._dir.path().join("state");
        tokio::time::timeout(Duration::from_secs(8), async {
            while !state.join("active-before-ack").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("fixture must be active with no reply or notification");
        assert!(!pending.is_finished());
        assert!(h.core.has_running_threads().await);
        let request = h.last_turn_start();
        let id = request["message"]["params"]["threadId"].as_str().unwrap();
        assert_eq!(
            h.core.archive_thread(id).await.unwrap_err().code,
            codes::ARCHIVE_STARTING
        );
        assert!(h.request_messages("turn/interrupt").is_empty());
        std::fs::write(state.join("release-ack"), "").unwrap();
        let snapshot = pending.await.unwrap().unwrap();
        wait_for_status(
            &mut events,
            &snapshot.thread_id,
            ThreadLifecycleStatus::Idle,
        )
        .await;
        assert!(!h.core.has_running_threads().await);
        assert!(h.core.visible_session(id).unwrap().last_sent_at.is_some());
        h.core.shutdown().await.unwrap();
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn relocation_rejects_aliased_documents_and_default_root_but_accepts_a_subfolder() {
    use std::fs;
    // Isolate the OS directory lookup without changing process-global env
    // variables in a multithreaded test runner.
    if std::env::var_os("RELAY_TEST_DOCUMENTS_ALIAS").is_none() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join("actual")).unwrap();
        std::os::unix::fs::symlink(home.path().join("actual"), home.path().join("Documents"))
            .unwrap();
        fs::write(
            home.path().join("user-dirs.dirs"),
            "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n",
        )
        .unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "relocation_rejects_aliased_documents_and_default_root_but_accepts_a_subfolder",
            ])
            .env("RELAY_TEST_DOCUMENTS_ALIAS", "1")
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let home = dirs::home_dir().unwrap();
    let alias = home.join("Documents");
    assert_eq!(dirs::document_dir().unwrap(), alias);
    let (launch, _) = harness("complete").await;
    let target = ConversationTarget::NewIndependent;
    let input = independent_input();
    assert!(
        launch
            .core
            .get_settings()
            .await
            .unwrap()
            .independent_root
            .is_none()
    );
    launch
        .core
        .save_draft(&target, input.clone())
        .await
        .unwrap();
    assert!(!alias.join("Relay").exists());
    let snapshot = launch.core.start_thread(&target, input).await.unwrap();
    let assigned = launch
        .core
        .resolve_target(&ConversationTarget::session(&snapshot.thread_id))
        .unwrap()
        .unwrap();
    assert_eq!(
        Path::new(&assigned.cwd).parent().unwrap(),
        home.join("actual/Relay")
    );
    assert_eq!(
        launch.last_turn_start()["message"]["params"]["cwd"],
        assigned.cwd
    );
    launch.core.shutdown().await.unwrap();

    let (h, root) = harness("reject_start").await;
    h.set_root(&root).await;
    let target = ConversationTarget::NewIndependent;
    let input = independent_input();
    h.core.save_draft(&target, input.clone()).await.unwrap();
    h.core
        .start_thread(&target, input.clone())
        .await
        .unwrap_err();
    let original = h.core.resolve_target(&target).unwrap();
    let submission = input.submission_id;
    for base in [&alias, &home.join("actual")] {
        for protected in [base.clone(), base.join("Relay")] {
            let error = h
                .core
                .relocate_directory(&target, protected.to_str().unwrap(), submission)
                .await
                .unwrap_err();
            assert_eq!(error.code, codes::DIRECTORY_INVALID);
            assert_eq!(h.core.resolve_target(&target).unwrap(), original);
        }
    }
    let notes = alias.join("Relay/notes");
    fs::create_dir(&notes).unwrap();
    h.core
        .relocate_directory(&target, notes.to_str().unwrap(), submission)
        .await
        .unwrap();
    let relocated = h.core.resolve_target(&target).unwrap().unwrap();
    assert_eq!(
        relocated.roots,
        vec![home.join("actual/Relay/notes").to_str().unwrap()]
    );
    assert_eq!(relocated.directory_id(), original.unwrap().directory_id());
    h.core.shutdown().await.unwrap();

    // Only the system Documents path is an allowed alias. Redirecting the
    // managed Relay root must still fail before a conversation is created.
    let relay = alias.join("Relay");
    let redirected = home.join("redirected");
    fs::rename(&relay, &redirected).unwrap();
    std::os::unix::fs::symlink(&redirected, &relay).unwrap();
    let (blocked, _) = harness("complete").await;
    let input = independent_input();
    blocked
        .core
        .save_draft(&target, input.clone())
        .await
        .unwrap();
    assert_eq!(
        blocked
            .core
            .start_thread(&target, input)
            .await
            .unwrap_err()
            .code,
        codes::DIRECTORY_INVALID
    );
    assert_eq!(blocked.count_rpc("thread/start"), 0);
    blocked.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn independent_length_limit_includes_file_references_before_allocation() {
    let (h, root) = harness("complete").await;
    h.set_root(&root).await;
    let target = ConversationTarget::NewIndependent;
    let mut input = independent_input();
    input.text = "a".repeat(1_100_000);
    let file = h._dir.path().join("report.txt");
    std::fs::write(&file, "notes").unwrap();
    for with_file in [false, true] {
        if with_file {
            input.text = "🗂".repeat(1_048_576);
            input.attachments.push(relay_lib::core::model::Attachment {
                id: "file".into(),
                path: file.to_str().unwrap().into(),
                ..Default::default()
            });
        }
        let saved = h.core.save_draft(&target, input.clone()).await.unwrap();
        let error = h
            .core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::INPUT_TOO_LARGE);
        assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(saved));
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert_eq!(h.count_rpc("model/list"), 0);
        assert_eq!(h.count_rpc("thread/start"), 0);
    }
    input.attachments.clear();
    h.core.save_draft(&target, input.clone()).await.unwrap();
    h.core.start_thread(&target, input).await.unwrap();
    assert_eq!(h.count_rpc("turn/start"), 1);
    h.core.shutdown().await.unwrap();
}

impl Harness {
    async fn set_default(&self, preset: ApprovalPreset) {
        self.core
            .update_settings(relay_lib::core::model::SettingsUpdate {
                default_approval_preset: Some(preset),
                ..Default::default()
            })
            .await
            .unwrap();
    }

    async fn reject_first(&self, input: &DraftInput) -> String {
        let target = ConversationTarget::NewIndependent;
        self.core.save_draft(&target, input.clone()).await.unwrap();
        let failure = self
            .core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        assert_eq!(failure.code, codes::CODEX_PROTOCOL_ERROR);
        let draft = self.core.get_draft(&target).await.unwrap().unwrap();
        let receipt = draft.recovery.unwrap();
        assert_eq!(
            receipt.phase,
            relay_lib::core::model::FirstDelivery::Created
        );
        receipt.thread_id.unwrap()
    }
}

#[tokio::test]
async fn independent_retry_keeps_the_folder_and_policy_when_codex_has_no_rollout() {
    let (mut h, root) = harness("reject_without_rollout").await;
    h.set_root(&root).await;
    let target = ConversationTarget::NewIndependent;
    let mut input = independent_input();
    input.options.approval_preset = None;
    h.set_default(ApprovalPreset::ReadOnly).await;
    let old = h.reject_first(&input).await;
    let original = h.core.resolve_target(&target).unwrap().unwrap();
    let file = Path::new(&original.cwd).join("work.txt");
    std::fs::write(&file, "retain").unwrap();
    h.set_default(ApprovalPreset::FullAccess).await;
    h.restart("unconfirmed_resume").await;
    // Catalog reads cannot prove that a thread was never persisted.
    assert!(
        h.core
            .open_thread(&old)
            .await
            .unwrap_err()
            .message
            .contains("thread not loaded")
    );
    input.text = "shorter".into();
    let pending = h.core.save_draft(&target, input.clone()).await.unwrap();
    let error = h
        .core
        .start_thread(&target, input.clone())
        .await
        .unwrap_err();
    assert!(error.message.contains("thread not loaded"));
    assert_eq!(
        h.core.get_draft(&target).await.unwrap().as_ref(),
        Some(&pending)
    );
    assert_eq!(h.count_rpc("thread/start"), 1);
    assert_eq!(h.count_rpc("thread/resume"), 1);
    for scenario in [
        "wrapped_resume",
        "internal_resume",
        "prefixed_resume",
        "other_resume",
    ] {
        h.restart(scenario).await;
        assert!(
            h.core.start_thread(&target, input.clone()).await.is_err(),
            "{scenario}"
        );
        assert_eq!(
            h.core.get_draft(&target).await.unwrap().as_ref(),
            Some(&pending)
        );
        assert_eq!(h.core.visible_session(&old).unwrap().thread_id, old);
        assert_eq!(h.count_rpc("thread/start"), 1);
    }
    h.restart("reject_start").await;
    let error = h
        .core
        .start_thread(&target, input.clone())
        .await
        .unwrap_err();
    assert!(error.message.contains("rejected start"));
    assert_eq!(h.count_rpc("thread/resume"), 6);
    assert!(h.core.visible_session(&old).is_err());
    h.restart("complete").await;
    let saved = h.core.get_draft(&target).await.unwrap().unwrap();
    assert_eq!(saved.input.text, input.text);
    assert_eq!(saved.input.submission_id, input.submission_id);
    assert_eq!(
        saved.recovery.unwrap().phase,
        relay_lib::core::model::FirstDelivery::Allocated
    );
    let snapshot = h.core.start_thread(&target, saved.input).await.unwrap();
    assert_ne!(snapshot.thread_id, old);
    assert_eq!(snapshot.directory_id, original.directory_id());
    assert_eq!(snapshot.options.approval_preset, ApprovalPreset::ReadOnly);
    assert_eq!(
        h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
        "readOnly"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), "retain");
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
    assert_eq!(h.count_rpc("thread/start"), 3);
    assert_eq!(h.count_rpc("turn/start"), 2);
    assert_eq!(h.count_rpc("thread/delete"), 0);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn independent_retry_cannot_inherit_an_override_as_codex_default() {
    for previous in [ApprovalPreset::WorkspaceWrite, ApprovalPreset::FullAccess] {
        let (h, root) = harness("turn_start_error").await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        input.options.approval_preset = Some(DraftApproval::Preset(previous));
        let id = h.reject_first(&input).await;
        input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::CodexDefault));
        h.core.save_draft(&target, input.clone()).await.unwrap();
        let error = h
            .core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::PERMISSIONS_RESET);
        assert_eq!(h.count_rpc("turn/start"), 1);
        assert_eq!(
            h.core.visible_session(&id).unwrap().options.approval_preset,
            previous
        );
        assert_eq!(
            h.core.get_draft(&target).await.unwrap().unwrap().input,
            input
        );
        input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
        assert_eq!(h.reject_first(&input).await, id);
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            "readOnly"
        );
        assert_eq!(h.count_rpc("thread/start"), 1);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn independent_app_default_reset_is_consumed_even_when_the_turn_is_rejected() {
    for initial in [ApprovalPreset::FullAccess, ApprovalPreset::ReadOnly] {
        let (mut h, root) = harness("turn_start_error").await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        input.options.approval_preset = Some(DraftApproval::Preset(initial));
        let id = h.reject_first(&input).await;
        h.set_default(ApprovalPreset::ReadOnly).await;
        input.options.approval_preset = Some(DraftApproval::AppDefault);
        assert_eq!(h.reject_first(&input).await, id);
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            "readOnly"
        );
        h.set_default(ApprovalPreset::FullAccess).await;
        h.restart("complete").await;
        let saved = h.core.get_draft(&target).await.unwrap().unwrap();
        assert_eq!(saved.input.options.approval_preset, None);
        assert_eq!(
            saved.recovery.unwrap().session_approval_preset,
            Some(ApprovalPreset::ReadOnly)
        );
        let sent = h.core.start_thread(&target, saved.input).await.unwrap();
        assert_eq!(sent.thread_id, id);
        assert_eq!(sent.options.approval_preset, ApprovalPreset::ReadOnly);
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            "readOnly"
        );
        assert_eq!(h.count_rpc("thread/start"), 1);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn independent_retry_blocks_permission_edits_during_preflight_and_preserves_newer_drafts() {
    for (reset, explicit) in [(false, false), (false, true), (true, false)] {
        let (h, root) = harness("turn_start_error").await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let mut input = independent_input();
        input.options.approval_preset =
            explicit.then_some(DraftApproval::Preset(ApprovalPreset::FullAccess));
        h.set_default(ApprovalPreset::FullAccess).await;
        let id = h.reject_first(&input).await;
        input = h.core.get_draft(&target).await.unwrap().unwrap().input;
        assert_eq!(input.options.approval_preset, None);
        if reset {
            h.set_default(ApprovalPreset::ReadOnly).await;
            input.options.approval_preset = Some(DraftApproval::AppDefault);
            h.core.save_draft(&target, input.clone()).await.unwrap();
        }
        let state = h._dir.path().join("state");
        std::fs::write(state.join("pause-models"), "").unwrap();
        let core = Arc::clone(&h.core);
        let retry = tokio::spawn(async move {
            core.start_thread(&ConversationTarget::NewIndependent, input)
                .await
        });
        tokio::time::timeout(Duration::from_secs(6), async {
            while !state.join("paused").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(!retry.is_finished());
        if !reset {
            let mut options = h.core.visible_session(&id).unwrap().options;
            options.approval_preset = ApprovalPreset::ReadOnly;
            assert_eq!(
                h.core
                    .set_thread_options(&id, options)
                    .await
                    .unwrap_err()
                    .code,
                codes::OPTIONS_BUSY
            );
        }
        let mut newer = independent_input();
        newer.text = "newer draft".into();
        newer.options.approval_preset = Some(DraftApproval::AppDefault);
        let saved = h.core.save_draft(&target, newer).await.unwrap();
        std::fs::write(state.join("release"), "").unwrap();
        assert_eq!(
            retry.await.unwrap().unwrap_err().code,
            codes::CODEX_PROTOCOL_ERROR
        );
        assert_eq!(
            h.core.visible_session(&id).unwrap().options.approval_preset,
            if reset {
                ApprovalPreset::ReadOnly
            } else {
                ApprovalPreset::FullAccess
            }
        );
        assert_eq!(
            h.last_turn_start()["message"]["params"]["sandboxPolicy"]["type"],
            if reset {
                "readOnly"
            } else {
                "dangerFullAccess"
            }
        );
        assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(saved));
        assert_eq!(h.count_rpc("turn/start"), 2);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn one_project_draft_revision_cannot_start_two_conversations() {
    let (h, path) = harness("pending_first_ack").await;
    let project = add_project(&h.core, &path).await;
    let target = ConversationTarget::project(project.id);
    let submitted = h.core.save_draft(&target, message("first")).await.unwrap();
    let core = h.core.clone();
    let first = submitted.clone();
    let starting = tokio::spawn(async move {
        core.start_draft(&first.target, first.input, first.revision)
            .await
    });
    wait_for_rpc(&h, "turn/start").await;
    let request = h.last_turn_start();
    let id = request["message"]["params"]["threadId"].as_str().unwrap();
    assert_eq!(
        h.core.archive_thread(id).await.unwrap_err().code,
        codes::ARCHIVE_STARTING
    );
    assert!(h.core.visible_session(id).unwrap().last_sent_at.is_none());
    let duplicate = h
        .core
        .start_draft(&target, submitted.input, submitted.revision)
        .await;
    h.core.hold_draft(&target, submitted.revision).unwrap();
    let newer = h.core.save_draft(&target, message("first")).await.unwrap();
    std::fs::write(h._dir.path().join("state/release-ack"), "").unwrap();
    starting.await.unwrap().unwrap();
    assert_eq!(duplicate.unwrap_err().code, codes::THREAD_NOT_READY);
    assert!(h.core.held_drafts(&target).unwrap().is_empty());
    assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(newer));
    h.core.shutdown().await.unwrap();
}

fn normalized_dir(path: &Path) -> String {
    relay_lib::core::directories::normalize_directory(path.to_str().unwrap()).unwrap()
}

async fn add_extra_folder(h: &Harness, project: &Project, make_primary: bool) -> Project {
    let extra = h._dir.path().join("extra");
    std::fs::create_dir(&extra).unwrap();
    h.core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: project.display_name.clone(),
            expected_folder_revision: project.folder_revision,
            folders: vec![
                folder_edit(
                    Some(&project.primary_folder_id),
                    &project.folders[0].path,
                    !make_primary,
                ),
                folder_edit(None, normalized_dir(&extra), make_primary),
            ],
        })
        .await
        .unwrap()
}

fn folder_edit(id: Option<&str>, path: impl Into<String>, primary: bool) -> ProjectFolderEdit {
    ProjectFolderEdit {
        id: id.map(str::to_owned),
        path: path.into(),
        primary,
    }
}

fn edit_folders(project: &Project, primary_index: usize) -> ProjectSettingsUpdate {
    ProjectSettingsUpdate {
        project_id: project.id,
        display_name: project.display_name.clone(),
        expected_folder_revision: project.folder_revision,
        folders: project
            .folders
            .iter()
            .enumerate()
            .map(|(index, folder)| {
                folder_edit(Some(&folder.id), &folder.path, index == primary_index)
            })
            .collect(),
    }
}

async fn wait_for_pause(state: &Path) {
    tokio::time::timeout(Duration::from_secs(6), async {
        while !state.join("paused").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn wait_for_turn_requests(
    h: &Harness,
    thread_id: &str,
    count: usize,
) -> Vec<serde_json::Value> {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            let requests = h.requests_for_thread("turn/start", thread_id);
            if requests.len() >= count {
                return requests;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {count} turn/start for {thread_id}"))
}

// The fixture logs turn/start before replying. The preceding turn may still
// appear idle while the queued turn is awaiting acknowledgement.
async fn wait_for_idle_and_empty_queue(core: &Arc<RelayCore>, thread_id: &str) {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            if core.open_thread(thread_id).await.is_ok_and(|snapshot| {
                snapshot.status == ThreadLifecycleStatus::Idle && snapshot.queue.is_empty()
            }) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {thread_id} to finish and drain its queue"));
}

#[cfg(unix)]
#[tokio::test]
async fn project_rename_keeps_trailing_spaces_in_folder_paths() {
    let (h, path) = harness("complete").await;
    let spaced = path.with_file_name("project ");
    std::fs::create_dir(&spaced).unwrap();
    let project = add_project(&h.core, &spaced).await;
    let saved = h
        .core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "  New name  ".into(),
            expected_folder_revision: project.folder_revision,
            folders: vec![folder_edit(
                Some(&project.primary_folder_id),
                &project.folders[0].path,
                true,
            )],
        })
        .await
        .unwrap();
    assert_eq!(saved.display_name, "New name");
    assert_eq!(saved.folders, project.folders);
    assert_eq!(saved.folder_revision, project.folder_revision);
    h.core.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn project_rename_rejects_redirected_folder_until_explicit_relocation() {
    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let other = h._dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::rename(&path, h._dir.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    let mut update = ProjectSettingsUpdate {
        project_id: project.id,
        display_name: "New name".into(),
        expected_folder_revision: project.folder_revision,
        folders: vec![folder_edit(
            Some(&project.primary_folder_id),
            &project.folders[0].path,
            true,
        )],
    };
    let error = h
        .core
        .update_project_settings(update.clone())
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::PROJECT_PATH_INVALID);
    assert_eq!(error.detail.as_ref(), Some(&project.folders[0].path));
    assert_eq!(
        h.core.list_projects().await.unwrap(),
        std::slice::from_ref(&project)
    );
    update.folders[0].path = normalized_dir(&other);
    let relocated = h.core.update_project_settings(update).await.unwrap();
    assert_eq!(relocated.primary_folder_id, project.primary_folder_id);
    assert_eq!(relocated.folders[0].path, normalized_dir(&other));
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_settings_validate_atomically_and_allow_shared_folders() {
    use std::fs;
    let (h, project_dir) = harness("complete").await;
    let core = &h.core;
    let project = add_project(core, &project_dir).await;
    assert_eq!(project.folder_revision, 1);
    assert_eq!(project.folders.len(), 1);
    let primary_id = project.primary_folder_id.clone();
    let primary = project.folders[0].path.clone();
    assert_eq!(primary, normalized_dir(&project_dir));

    let extra = h._dir.path().join("extra");
    let nested = h._dir.path().join("nested");
    fs::create_dir(&extra).unwrap();
    fs::create_dir(&nested).unwrap();
    let extra = normalized_dir(&extra);
    let nested = normalized_dir(&nested);

    let saved = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "  Research project  ".into(),
            expected_folder_revision: 1,
            folders: vec![
                folder_edit(Some(&primary_id), primary.clone(), true),
                folder_edit(None, extra.clone(), false),
                folder_edit(None, nested.clone(), false),
            ],
        })
        .await
        .unwrap();
    assert_eq!(saved.display_name, "Research project");
    assert_eq!(saved.folder_revision, 2);
    assert_eq!(saved.primary_folder_id, primary_id);
    assert_eq!(
        saved
            .folders
            .iter()
            .map(|folder| folder.path.as_str())
            .collect::<Vec<_>>(),
        vec![primary.as_str(), extra.as_str(), nested.as_str()]
    );
    assert_eq!(saved.folders[0].id, primary_id);
    assert_ne!(saved.folders[1].id, saved.folders[2].id);
    let location = core
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(
        location.roots,
        vec![primary.clone(), extra.clone(), nested.clone()]
    );
    assert_eq!(location.available_roots, location.roots);
    assert!(location.unavailable_roots.is_empty());
    assert_eq!(location.cwd, primary);
    assert_eq!(location.folder_revision, Some(2));

    // A stale page cannot overwrite the committed revision nor partially apply.
    let stale = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "Stale".into(),
            expected_folder_revision: 1,
            folders: vec![folder_edit(Some(&primary_id), primary.clone(), true)],
        })
        .await
        .unwrap_err();
    assert_eq!(stale.code, codes::PROJECT_CONFLICT);
    let committed = core
        .list_projects()
        .await
        .unwrap()
        .into_iter()
        .find(|item| item.id == project.id)
        .unwrap();
    assert_eq!(committed.display_name, "Research project");

    // Same canonical path is rejected, including dot segments and symlinks.
    let duplicate = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "Duplicate".into(),
            expected_folder_revision: 2,
            folders: vec![
                folder_edit(Some(&primary_id), primary.clone(), true),
                folder_edit(Some(&saved.folders[1].id), extra.clone(), false),
                folder_edit(None, format!("{extra}/."), false),
            ],
        })
        .await
        .unwrap_err();
    assert_eq!(duplicate.code, codes::PROJECT_ALREADY_EXISTS);

    #[cfg(unix)]
    {
        let alias = h._dir.path().join("extra-alias");
        std::os::unix::fs::symlink(&extra, &alias).unwrap();
        let duplicate = core
            .update_project_settings(ProjectSettingsUpdate {
                project_id: project.id,
                display_name: "Duplicate alias".into(),
                expected_folder_revision: 2,
                folders: vec![
                    folder_edit(Some(&primary_id), primary.clone(), true),
                    folder_edit(Some(&saved.folders[1].id), extra.clone(), false),
                    folder_edit(None, alias.to_str().unwrap(), false),
                ],
            })
            .await
            .unwrap_err();
        assert_eq!(duplicate.code, codes::PROJECT_ALREADY_EXISTS);
    }

    let missing = h._dir.path().join("missing");
    let invalid = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "Invalid".into(),
            expected_folder_revision: 2,
            folders: vec![
                folder_edit(Some(&primary_id), primary.clone(), true),
                folder_edit(None, missing.to_str().unwrap(), false),
            ],
        })
        .await
        .unwrap_err();
    assert_eq!(invalid.code, codes::PROJECT_PATH_INVALID);
    assert_eq!(invalid.detail.as_deref(), missing.to_str());

    for (display_name, folders) in [
        (
            "No primary",
            vec![
                folder_edit(Some(&primary_id), primary.clone(), false),
                folder_edit(Some(&saved.folders[1].id), extra.clone(), false),
            ],
        ),
        (
            "Two primaries",
            vec![
                folder_edit(Some(&primary_id), primary.clone(), true),
                folder_edit(Some(&saved.folders[1].id), extra.clone(), true),
            ],
        ),
        ("No folders", Vec::new()),
        (
            "Empty name",
            vec![folder_edit(Some(&primary_id), primary.clone(), true)],
        ),
    ] {
        let error = core
            .update_project_settings(ProjectSettingsUpdate {
                project_id: project.id,
                display_name: if display_name == "Empty name" {
                    "  ".into()
                } else {
                    display_name.into()
                },
                expected_folder_revision: 2,
                folders,
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::INVALID_REQUEST, "{display_name}");
    }
    // None of the rejected saves changed the committed state.
    let unchanged = core
        .list_projects()
        .await
        .unwrap()
        .into_iter()
        .find(|item| item.id == project.id)
        .unwrap();
    assert_eq!(unchanged.folder_revision, 2);
    assert_eq!(unchanged.folders.len(), 3);

    // Renaming only does not advance the folder revision.
    let renamed = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "Only renamed".into(),
            expected_folder_revision: 2,
            folders: saved
                .folders
                .iter()
                .map(|folder| {
                    folder_edit(
                        Some(&folder.id),
                        folder.path.clone(),
                        folder.id == primary_id,
                    )
                })
                .collect(),
        })
        .await
        .unwrap();
    assert_eq!(renamed.display_name, "Only renamed");
    assert_eq!(renamed.folder_revision, 2);

    // A shared folder may belong to another project as well.
    let ProjectAddResult::Added { project: shared } = core.add_project(&extra, None).await.unwrap()
    else {
        panic!("expected a new project sharing the extra folder");
    };
    assert_ne!(shared.id, project.id);
    assert_eq!(shared.folders.len(), 1);
    assert_eq!(shared.folders[0].path, extra);
    assert_eq!(core.list_projects().await.unwrap().len(), 2);

    // Switching primary preserves folder ids and updates the resolved cwd.
    let snapshot_after_switch = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "Only renamed".into(),
            expected_folder_revision: 2,
            folders: vec![
                folder_edit(Some(&primary_id), primary.clone(), false),
                folder_edit(Some(&renamed.folders[1].id), extra.clone(), true),
                folder_edit(Some(&renamed.folders[2].id), nested.clone(), false),
            ],
        })
        .await
        .unwrap();
    assert_eq!(snapshot_after_switch.folder_revision, 3);
    assert_eq!(
        snapshot_after_switch.primary_folder_id,
        renamed.folders[1].id
    );
    assert_eq!(snapshot_after_switch.folders[0].id, primary_id);
    let location = core
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(location.cwd, extra);
    assert_eq!(location.folder_revision, Some(3));

    // Removing the former primary after selecting another primary keeps disk files.
    let removed_old = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: "Only renamed".into(),
            expected_folder_revision: 3,
            folders: vec![
                folder_edit(Some(&renamed.folders[1].id), extra.clone(), true),
                folder_edit(Some(&renamed.folders[2].id), nested.clone(), false),
            ],
        })
        .await
        .unwrap();
    assert_eq!(removed_old.folder_revision, 4);
    assert_eq!(removed_old.folders.len(), 2);
    assert!(Path::new(&primary).is_dir());
    let location = core
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(location.cwd, extra);
    assert_eq!(location.roots, vec![extra.clone(), nested.clone()]);
    assert_eq!(location.available_roots, location.roots);

    // Codex defaults are read with the new primary folder.
    let defaults = core
        .codex_defaults(&ConversationTarget::project(project.id))
        .await
        .unwrap();
    assert_eq!(defaults.model.as_deref(), Some("gpt-5-mini"));
    let reads = h.request_messages("config/read");
    assert_eq!(reads.last().unwrap()["params"]["cwd"], extra);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn multi_root_search_returns_unique_absolute_paths_and_sends_exact_reference_text() {
    use std::fs;
    let (h, project_dir) = harness("complete").await;
    let core = &h.core;
    let project = add_project(core, &project_dir).await;
    let primary = project.folders[0].path.clone();
    let extra = h._dir.path().join("extra");
    let extra_sub = extra.join("sub");
    fs::create_dir_all(&extra_sub).unwrap();
    let extra = normalized_dir(&extra);
    let extra_sub = normalized_dir(&extra_sub);
    for dir in [&primary, &extra, &extra_sub] {
        fs::write(Path::new(dir).join("same.md"), "notes").unwrap();
    }
    fs::write(Path::new(&primary).join("报告 2026.md"), "primary report").unwrap();
    fs::write(Path::new(&extra_sub).join("报告 2026.md"), "extra report").unwrap();
    #[cfg(unix)]
    fs::write(Path::new(&primary).join("quote\"name.txt"), "quote").unwrap();
    core.update_project_settings(ProjectSettingsUpdate {
        project_id: project.id,
        display_name: project.display_name.clone(),
        expected_folder_revision: 1,
        folders: vec![
            folder_edit(Some(&project.primary_folder_id), primary.clone(), true),
            folder_edit(None, extra.clone(), false),
            folder_edit(None, extra_sub.clone(), false),
        ],
    })
    .await
    .unwrap();

    let target = ConversationTarget::project(project.id);
    let same = core.search_files(&target, "same").await.unwrap();
    assert_eq!(same.len(), 3);
    let mut absolute = same
        .iter()
        .map(|file| file.absolute_path.clone())
        .collect::<Vec<_>>();
    absolute.sort();
    absolute.dedup();
    assert_eq!(absolute.len(), 3);
    let nested_hit = same
        .iter()
        .find(|file| file.absolute_path == Path::new(&extra_sub).join("same.md").to_str().unwrap())
        .unwrap();
    assert_eq!(nested_hit.root, extra_sub);
    assert_eq!(nested_hit.path, "same.md");
    let primary_hit = same
        .iter()
        .find(|file| file.absolute_path == Path::new(&primary).join("same.md").to_str().unwrap())
        .unwrap();
    assert_eq!(primary_hit.root, primary);
    assert_eq!(primary_hit.path, "same.md");
    let search_request = h.request_messages("fuzzyFileSearch").pop().unwrap();
    assert_eq!(
        search_request["params"]["roots"],
        serde_json::json!([primary, extra, extra_sub])
    );

    let report = core.search_files(&target, "报告 2026").await.unwrap();
    assert_eq!(report.len(), 2);
    assert!(report.iter().any(|file| {
        file.file_name == "报告 2026.md"
            && file.root == extra_sub
            && file.path == "报告 2026.md"
            && file.absolute_path == Path::new(&extra_sub).join("报告 2026.md").to_str().unwrap()
    }));
    #[cfg(unix)]
    {
        let quoted = core.search_files(&target, "quote").await.unwrap();
        assert_eq!(quoted.len(), 1);
        assert_eq!(quoted[0].file_name, "quote\"name.txt");
        assert_eq!(
            quoted[0].absolute_path,
            Path::new(&primary)
                .join("quote\"name.txt")
                .to_str()
                .unwrap()
        );
    }

    // A session in the project resolves the same multi-root scope.
    let mut events = core.subscribe_events();
    let snapshot = core
        .start_thread(
            &target,
            DraftInput {
                text: "start".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Idle).await;
    core.search_files(&ConversationTarget::session(&thread_id), "same")
        .await
        .unwrap();
    let session_search = h.request_messages("fuzzyFileSearch").pop().unwrap();
    assert_eq!(
        session_search["params"]["roots"],
        serde_json::json!([primary, extra, extra_sub])
    );

    // @ references are plain forwarded text; ensure exact quoted paths reach Codex.
    let reference = format!(
        "@\"{}\"",
        Path::new(&extra_sub).join("报告 2026.md").display()
    );
    core.save_draft(
        &target,
        DraftInput {
            text: format!("read {reference}"),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    core.send_message(&thread_id, &format!("read {reference}"), &[])
        .await
        .unwrap();
    wait_for_turn_requests(&h, &thread_id, 2).await;
    wait_for_idle_and_empty_queue(core, &thread_id).await;
    let turn = h.last_turn_start();
    let input = &turn["message"]["params"]["input"][0]["text"];
    assert_eq!(input.as_str(), Some(format!("read {reference}").as_str()));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn every_permission_preset_uses_all_project_roots_across_lifecycle() {
    use std::fs;
    let (mut h, project_dir) = harness("complete").await;
    let project = add_project(&h.core, &project_dir).await;
    let primary = project.folders[0].path.clone();
    let saved = add_extra_folder(&h, &project, false).await;
    let extra = saved.folders[1].path.clone();
    let roots = vec![primary.clone(), extra.clone()];

    let presets = [
        (ApprovalPreset::CodexDefault, None),
        (
            ApprovalPreset::ReadOnly,
            Some(("readOnly", "on-request", "user")),
        ),
        (
            ApprovalPreset::WorkspaceWrite,
            Some(("workspaceWrite", "on-request", "user")),
        ),
        (
            ApprovalPreset::AutoReview,
            Some(("workspaceWrite", "on-request", "auto_review")),
        ),
        (
            ApprovalPreset::FullAccess,
            Some(("dangerFullAccess", "never", "user")),
        ),
    ];
    let hold = h._dir.path().join("state").join("hold");
    let mut events = h.core.subscribe_events();
    let mut threads = Vec::new();
    for (preset, expected) in presets {
        let assert_request = |params: &serde_json::Value, turn: bool| {
            assert_eq!(params["cwd"], primary, "{preset:?}");
            assert_eq!(
                params["runtimeWorkspaceRoots"],
                serde_json::json!(roots),
                "{preset:?}"
            );
            if let Some((sandbox, policy, reviewer)) = expected {
                assert_eq!(params["approvalPolicy"], policy, "{preset:?}");
                assert_eq!(params["approvalsReviewer"], reviewer, "{preset:?}");
                if turn {
                    let actual = &params["sandboxPolicy"];
                    assert_eq!(actual["type"], sandbox, "{preset:?}");
                    if sandbox == "workspaceWrite" {
                        assert_eq!(
                            actual["writableRoots"],
                            serde_json::json!(roots),
                            "{preset:?}"
                        );
                    } else {
                        assert!(actual.get("writableRoots").is_none(), "{preset:?}");
                    }
                } else {
                    assert_eq!(params["sandbox"], "read-only", "{preset:?}");
                }
            } else {
                for key in [
                    "sandbox",
                    "sandboxPolicy",
                    "approvalPolicy",
                    "approvalsReviewer",
                ] {
                    assert!(params.get(key).is_none(), "unexpected {key} for {preset:?}");
                }
            }
        };
        fs::write(&hold, "").unwrap();
        let snapshot = h
            .core
            .start_thread(
                &ConversationTarget::project(project.id),
                DraftInput {
                    text: format!("start {preset:?}"),
                    options: DraftOptions {
                        approval_preset: Some(DraftApproval::Preset(preset)),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let thread_id = snapshot.thread_id.clone();
        wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Running).await;
        let start = h.request_messages("thread/start").pop().unwrap();
        assert_request(&start["params"], false);
        let first_turns = h.requests_for_thread("turn/start", &thread_id);
        assert_eq!(first_turns.len(), 1, "{preset:?}");
        assert_request(&first_turns[0]["params"], true);

        // Queue delivery when the turn ends uses the same roots and preset.
        h.core
            .queue_message(&thread_id, &format!("queued {preset:?}"), &[], "turn-1")
            .await
            .unwrap();
        fs::remove_file(&hold).unwrap();
        interrupt_and_resume(&h.core, &thread_id).await;
        let turns = wait_for_turn_requests(&h, &thread_id, 2).await;
        let queued = &turns[1]["params"];
        assert_request(queued, true);
        assert!(
            queued["input"][0]["text"]
                .as_str()
                .unwrap()
                .contains("queued")
        );
        wait_for_idle_and_empty_queue(&h.core, &thread_id).await;

        // A direct send also carries every root and the selected preset.
        h.core
            .send_message(&thread_id, &format!("direct {preset:?}"), &[])
            .await
            .unwrap();
        let turns = wait_for_turn_requests(&h, &thread_id, 3).await;
        assert_request(&turns[2]["params"], true);
        wait_for_idle_and_empty_queue(&h.core, &thread_id).await;
        threads.push((thread_id, preset));
    }

    // Resume and fork after a process restart both receive the full folder scope.
    h.restart("complete").await;
    for (thread_id, preset) in &threads {
        let snapshot = h.core.open_thread(thread_id).await.unwrap();
        assert_eq!(snapshot.folder_revision, Some(2), "{preset:?}");
        let resume = h
            .requests_for_thread("thread/resume", thread_id)
            .pop()
            .unwrap();
        assert_eq!(resume["params"]["cwd"], primary, "{preset:?}");
        assert_eq!(
            resume["params"]["runtimeWorkspaceRoots"],
            serde_json::json!(roots),
            "{preset:?}"
        );
        if *preset == ApprovalPreset::CodexDefault {
            assert!(resume["params"].get("sandbox").is_none(), "{preset:?}");
        } else {
            assert_eq!(resume["params"]["sandbox"], "read-only", "{preset:?}");
        }

        let forked = h.core.fork_thread(thread_id).await.unwrap();
        assert_eq!(forked.project_id, Some(project.id), "{preset:?}");
        assert_eq!(forked.folder_revision, Some(2), "{preset:?}");
        let fork = h
            .requests_for_thread("thread/fork", thread_id)
            .pop()
            .unwrap();
        assert_eq!(fork["params"]["cwd"], primary, "{preset:?}");
        assert_eq!(
            fork["params"]["runtimeWorkspaceRoots"],
            serde_json::json!(roots),
            "{preset:?}"
        );
        if *preset == ApprovalPreset::CodexDefault {
            assert!(fork["params"].get("sandbox").is_none(), "{preset:?}");
        } else {
            assert_eq!(fork["params"]["sandbox"], "read-only", "{preset:?}");
        }
    }

    // Opening a subagent shares the root thread's resolved folder scope even
    // when it takes the resume path for an empty child rollout.
    let (first_thread, _) = &threads[0];
    h.add_child(first_thread);
    let child_path = h._dir.path().join("state").join("thread-child.json");
    let mut child: serde_json::Value =
        serde_json::from_slice(&fs::read(&child_path).unwrap()).unwrap();
    child["turns"] = serde_json::json!([]);
    fs::write(&child_path, child.to_string()).unwrap();
    let subagent = h
        .core
        .open_subagent(first_thread, "thread-child")
        .await
        .unwrap();
    assert!(subagent.read_only);
    assert_eq!(subagent.folder_revision, Some(2));
    let child_resume = h
        .requests_for_thread("thread/resume", "thread-child")
        .pop()
        .unwrap();
    assert_eq!(child_resume["params"]["cwd"], primary);
    assert_eq!(
        child_resume["params"]["runtimeWorkspaceRoots"],
        serde_json::json!(roots)
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn unavailable_folders_are_excluded_relocated_and_never_widen_access() {
    use std::fs;
    let (h, project_dir) = harness("complete").await;
    let core = &h.core;
    let project = add_project(core, &project_dir).await;
    let primary = project.folders[0].path.clone();
    let saved = add_extra_folder(&h, &project, false).await;
    let extra = saved.folders[1].path.clone();
    assert_eq!(saved.folder_revision, 2);
    let extra_id = saved.folders[1].id.clone();
    fs::write(Path::new(&primary).join("README.md"), "readme").unwrap();

    // An offline extra folder is reported and excluded, while primary still works.
    let parked = h._dir.path().join("extra-parked");
    fs::rename(&extra, &parked).unwrap();
    let location = core
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(location.roots, vec![primary.clone(), extra.clone()]);
    assert_eq!(location.available_roots, vec![primary.clone()]);
    assert_eq!(location.unavailable_roots, vec![extra.clone()]);
    core.search_files(&ConversationTarget::project(project.id), "README")
        .await
        .unwrap();
    let search = h.request_messages("fuzzyFileSearch").pop().unwrap();
    assert_eq!(search["params"]["roots"], serde_json::json!([primary]));

    fs::write(h._dir.path().join("state/release-cwd"), "").unwrap();
    let mut events = core.subscribe_events();
    let snapshot = core
        .start_thread(
            &ConversationTarget::project(project.id),
            DraftInput {
                text: "start with offline extra".into(),
                options: DraftOptions {
                    approval_preset: Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite)),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Idle).await;
    let start = h.request_messages("thread/start").pop().unwrap();
    assert_eq!(
        start["params"]["runtimeWorkspaceRoots"],
        serde_json::json!([primary])
    );
    let first_turn = &h.requests_for_thread("turn/start", &thread_id)[0]["params"];
    assert_eq!(
        first_turn["runtimeWorkspaceRoots"],
        serde_json::json!([primary])
    );
    assert_eq!(
        first_turn["sandboxPolicy"]["writableRoots"],
        serde_json::json!([primary])
    );

    // Restoring the folder makes it available again on the next turn.
    fs::rename(&parked, &extra).unwrap();
    core.send_message(&thread_id, "after extra returns", &[])
        .await
        .unwrap();
    let turns = wait_for_turn_requests(&h, &thread_id, 2).await;
    assert_eq!(
        turns[1]["params"]["runtimeWorkspaceRoots"],
        serde_json::json!([primary, extra])
    );
    assert_eq!(
        turns[1]["params"]["sandboxPolicy"]["writableRoots"],
        serde_json::json!([primary, extra])
    );
    wait_for_idle_and_empty_queue(core, &thread_id).await;
    let turns_before_missing_primary = h.requests_for_thread("turn/start", &thread_id).len();

    // Primary going offline blocks execution instead of silently falling back to extra.
    let primary_parked = h._dir.path().join("primary-parked");
    fs::rename(&primary, &primary_parked).unwrap();
    let location = core
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(location.cwd, primary);
    assert!(location.unavailable_roots.contains(&primary));
    let error = core
        .send_message(&thread_id, "blocked while primary missing", &[])
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::PROJECT_PATH_INVALID);
    assert_eq!(error.detail.as_deref(), Some(primary.as_str()));
    assert_eq!(
        h.requests_for_thread("turn/start", &thread_id).len(),
        turns_before_missing_primary
    );
    let search_error = core
        .search_files(&ConversationTarget::project(project.id), "README")
        .await
        .unwrap_err();
    assert_eq!(search_error.code, codes::PROJECT_PATH_INVALID);

    // Relocating the primary folder keeps its id and restores availability.
    let replacement_dir = h._dir.path().join("primary-replacement");
    fs::create_dir(&replacement_dir).unwrap();
    let replacement = normalized_dir(&replacement_dir);
    let recovered = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: project.display_name.clone(),
            expected_folder_revision: 2,
            folders: vec![
                folder_edit(Some(&project.primary_folder_id), replacement.clone(), true),
                folder_edit(Some(&extra_id), extra.clone(), false),
            ],
        })
        .await
        .unwrap();
    assert_eq!(recovered.folder_revision, 3);
    assert_eq!(recovered.primary_folder_id, project.primary_folder_id);
    let location = core
        .resolve_target(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(location.cwd, replacement);
    assert_eq!(
        location.available_roots,
        vec![replacement.clone(), extra.clone()]
    );
    assert!(location.unavailable_roots.is_empty());
    core.send_message(&thread_id, "after primary relocation", &[])
        .await
        .unwrap();
    let turns = wait_for_turn_requests(&h, &thread_id, turns_before_missing_primary + 1).await;
    let moved = &turns.last().unwrap()["params"];
    assert_eq!(moved["cwd"], replacement);
    assert_eq!(
        moved["runtimeWorkspaceRoots"],
        serde_json::json!([replacement, extra])
    );
    assert_eq!(
        moved["sandboxPolicy"]["writableRoots"],
        serde_json::json!([replacement, extra])
    );
    wait_for_idle_and_empty_queue(core, &thread_id).await;
    assert!(primary_parked.is_dir());
    core.shutdown().await.unwrap();
}

async fn confirm_changed_queue(core: &RelayCore, id: &str) {
    let context = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let snapshot = core.open_thread(id).await.unwrap();
            if let Some(QueuePause::Configuration { context }) = snapshot.queue[0].pause.clone() {
                break context;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("missing configuration warning");
    core.resume_queue(id, Some(context)).await.unwrap();
}

#[tokio::test]
async fn project_queue_rechecks_both_root_lists_after_plan_lookup() {
    let (h, path) = harness("slow_plan").await;
    let single = add_project(&h.core, &path).await;
    let project = add_extra_folder(&h, &single, false).await;
    let primary = &project.folders[0].path;
    let state = h._dir.path().join("state");
    std::fs::write(state.join("release-plan"), "").unwrap();
    let mut input = message("first");
    input.options.plan_mode = true;
    input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite));
    let first = h
        .core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap();
    let id = &first.thread_id;
    h.core
        .queue_message(id, "queued", &[], "turn-1")
        .await
        .unwrap();
    h.core.pause_queue(id).await.unwrap();
    let mut events = h.core.subscribe_events();
    std::fs::write(state.join("release-turn"), "").unwrap();
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    h.core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: project.display_name.clone(),
            expected_folder_revision: project.folder_revision,
            folders: vec![folder_edit(Some(&project.primary_folder_id), primary, true)],
        })
        .await
        .unwrap();
    assert!(Path::new(&project.folders[1].path).is_dir());
    h.core.resume_queue(id, None).await.unwrap();
    confirm_changed_queue(&h.core, id).await;
    let turns = wait_for_turn_requests(&h, id, 2).await;
    let params = &turns[1]["params"];
    assert_eq!(params["cwd"], *primary);
    assert_eq!(
        params["runtimeWorkspaceRoots"],
        serde_json::json!([primary])
    );
    assert_eq!(
        params["sandboxPolicy"]["writableRoots"],
        serde_json::json!([primary])
    );
    wait_for_idle_and_empty_queue(&h.core, id).await;
    assert!(h.core.open_thread(id).await.unwrap().queue.is_empty());
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_queue_requires_confirmation_and_uses_new_plan_defaults_after_a_move() {
    let (h, path) = harness("steer_complete").await;
    let project = add_project(&h.core, &path).await;
    let mut input = message("first");
    input.options.plan_mode = true;
    input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap()
        .thread_id;
    h.core
        .queue_message(&id, "keep me", &[], "turn-1")
        .await
        .unwrap();
    h.core.pause_queue(&id).await.unwrap();
    let mut events = h.core.subscribe_events();
    h.core
        .steer_message(&id, "finish", &[], "turn-1")
        .await
        .unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let changed = add_extra_folder(&h, &project, true).await;
    h.core.resume_queue(&id, None).await.unwrap();
    confirm_changed_queue(&h.core, &id).await;
    wait_for_idle_and_empty_queue(&h.core, &id).await;
    h.core.send_message(&id, "retry", &[]).await.unwrap();
    let turns = wait_for_turn_requests(&h, &id, 3).await;
    for turn in &turns[1..] {
        assert_eq!(turn["params"]["cwd"], changed.folders[1].path);
        assert_eq!(
            turn["params"]["collaborationMode"]["settings"]["model"],
            "gpt-5-mini"
        );
    }
    assert_eq!(turns[1]["params"]["input"][0]["text"], "keep me");
    wait_for_idle_and_empty_queue(&h.core, &id).await;
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_resume_rechecks_roots_after_initialization_and_unarchive() {
    for (pause, switch_primary) in [
        ("initialize", false),
        ("thread/unarchive", false),
        ("initialize", true),
    ] {
        let (mut h, path) = harness("complete").await;
        let project = add_project(&h.core, &path).await;
        let project = add_extra_folder(&h, &project, false).await;
        let target = ConversationTarget::project(project.id);
        let id = h
            .core
            .start_thread(&target, message("first"))
            .await
            .unwrap()
            .thread_id;
        wait_for_idle_and_empty_queue(&h.core, &id).await;
        if pause == "thread/unarchive" {
            h.core.archive_thread(&id).await.unwrap();
            relay_lib::store::Store::open(&h._dir.path().join("relay.sqlite"))
                .unwrap()
                .set_session_archived(&id, None)
                .unwrap();
        }
        h.restart("paused_cwd").await;
        let state = h._dir.path().join("state");
        std::fs::write(state.join("pause"), pause).unwrap();
        let change = async {
            wait_for_pause(&state).await;
            let mut update = edit_folders(&project, usize::from(switch_primary));
            if !switch_primary {
                update.folders.pop();
            }
            let saved = h.core.update_project_settings(update).await.unwrap();
            std::fs::write(state.join("release"), "").unwrap();
            saved
        };
        let (result, saved) = tokio::join!(h.core.open_thread(&id), change);
        let resumes = h.requests_for_thread("thread/resume", &id);
        if switch_primary {
            assert!(resumes.is_empty());
            assert_eq!(result.unwrap_err().code, codes::THREAD_NOT_READY);
            let retry = h.core.open_thread(&id).await.unwrap();
            assert_eq!(retry.project_cwd.as_ref(), Some(&project.folders[1].path));
        } else {
            assert_eq!(resumes.len(), 1);
            assert_eq!(
                resumes.last().unwrap()["params"]["runtimeWorkspaceRoots"],
                serde_json::json!([project.folders[0].path])
            );
            assert_eq!(result.unwrap().folder_revision, Some(saved.folder_revision));
        }
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_directory_fork_drops_a_folder_removed_during_initialization() {
    fork_while_editing_folders(false).await;
}

#[tokio::test]
async fn project_directory_fork_stops_before_dispatch_if_the_primary_changes() {
    fork_while_editing_folders(true).await;
}

async fn directory_source(scenario: &str, multi: bool) -> (Harness, Project, String) {
    let (mut h, path) = harness("complete").await;
    let mut project = add_project(&h.core, &path).await;
    if multi {
        project = add_extra_folder(&h, &project, false).await;
    }
    let target = ConversationTarget::project(project.id);
    let first = h
        .core
        .start_thread(&target, message("first"))
        .await
        .unwrap();
    wait_for_idle_and_empty_queue(&h.core, &first.thread_id).await;
    h.restart(scenario).await;
    (h, project, first.thread_id)
}

async fn switch_primary(h: &Harness, project: &Project) -> Project {
    h.core
        .update_project_settings(edit_folders(project, 1))
        .await
        .unwrap()
}

fn assert_requested_folders(h: &Harness, method: &str, project: &Project) {
    let requests = h.request_messages(method);
    assert_eq!(requests.len(), 1, "{method}");
    let params = &requests[0]["params"];
    let roots: Vec<_> = project.folders.iter().map(|f| &f.path).collect();
    assert_eq!(params["cwd"], project.primary_folder().unwrap().path);
    assert_eq!(params["runtimeWorkspaceRoots"], serde_json::json!(roots));
}

async fn fork_while_editing_folders(switch_primary: bool) {
    let (h, project, id) = directory_source("paused_cwd", true).await;
    let state = h._dir.path().join("state");
    std::fs::write(state.join("pause"), "initialize").unwrap();
    let change = async {
        wait_for_pause(&state).await;
        let mut edit = edit_folders(&project, usize::from(switch_primary));
        if !switch_primary {
            edit.folders.pop();
        }
        let saved = h.core.update_project_settings(edit).await.unwrap();
        std::fs::write(state.join("release"), "").unwrap();
        saved
    };
    let (result, saved) = tokio::join!(h.core.fork_thread(&id), change);
    let child = if switch_primary {
        assert!(h.request_messages("thread/fork").is_empty());
        assert_eq!(result.unwrap_err().code, codes::THREAD_NOT_READY);
        h.core.fork_thread(&id).await.unwrap()
    } else {
        result.unwrap()
    };
    // A subsequent resume can use the new roots even if the fork did not.
    assert_requested_folders(&h, "thread/fork", &saved);
    assert_eq!(child.folder_revision, Some(saved.folder_revision));
    assert_eq!(
        child.project_cwd.unwrap(),
        saved.primary_folder().unwrap().path
    );
    assert_eq!(h.count_rpc("turn/start"), 1);
    assert_eq!(h.count_rpc("thread/delete"), 0);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_directory_start_rejects_another_primary_in_the_same_roots() {
    let (h, path) = harness("wrong_effective_cwd").await;
    let project = add_project(&h.core, &path).await;
    let project = add_extra_folder(&h, &project, false).await;
    let target = ConversationTarget::project(project.id);
    let draft = h.core.save_draft(&target, message("keep")).await.unwrap();
    let result = h
        .core
        .start_draft(&target, draft.input.clone(), draft.revision)
        .await;
    assert_requested_folders(&h, "thread/start", &project);
    assert_eq!(result.unwrap_err().code, codes::CODEX_PROTOCOL_ERROR);
    assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(draft));
    assert_eq!(h.count_rpc("turn/start"), 0);
    assert_eq!(h.count_rpc("thread/delete"), 0);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_directory_resume_rejects_an_unconfirmed_primary_switch() {
    for scenario in ["wrong_effective_cwd", "missing_effective_cwd"] {
        let (h, project, id) = directory_source(scenario, true).await;
        let changed = switch_primary(&h, &project).await;
        let target = ConversationTarget::session(&id);
        let draft = h.core.save_draft(&target, message("keep")).await.unwrap();
        let result = h.core.open_thread(&id).await;
        assert_requested_folders(&h, "thread/resume", &changed);
        assert_eq!(result.unwrap_err().code, codes::CODEX_PROTOCOL_ERROR);
        assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(draft));
        assert!(h.core.visible_session(&id).is_ok());
        assert_eq!(h.count_rpc("turn/start"), 1);
        assert_eq!(h.count_rpc("thread/delete"), 0);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_directory_fork_does_not_register_or_delete_an_unverified_child() {
    for scenario in ["wrong_effective_cwd", "missing_effective_cwd"] {
        let (h, project, id) = directory_source(scenario, true).await;
        let changed = switch_primary(&h, &project).await;
        let error = h.core.fork_thread(&id).await.unwrap_err();
        assert_requested_folders(&h, "thread/fork", &changed);
        assert_eq!(error.code, codes::FORK_UNVERIFIED);
        let child = error.detail.unwrap();
        assert_ne!(child, id);
        assert!(h.core.visible_session(&child).is_err());
        assert!(h.core.visible_session(&id).is_ok());
        assert_eq!(h.count_rpc("thread/resume"), 0);
        assert_eq!(h.count_rpc("thread/delete"), 0);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_directory_accepts_historical_cwd_and_legacy_single_root_replies() {
    for (scenario, multi) in [
        ("historical_thread_cwd", true),
        ("missing_effective_cwd", false),
    ] {
        let (h, mut project, id) = directory_source(scenario, multi).await;
        if multi {
            project = switch_primary(&h, &project).await;
        }
        let expected = &project.primary_folder().unwrap().path;
        let reopened = h.core.open_thread(&id).await.unwrap();
        assert_requested_folders(&h, "thread/resume", &project);
        assert_eq!(reopened.project_cwd.as_ref(), Some(expected));
        let child = h.core.fork_thread(&id).await.unwrap();
        assert_requested_folders(&h, "thread/fork", &project);
        assert_eq!(child.project_cwd.as_ref(), Some(expected));
        assert_eq!(h.count_rpc("turn/start"), 1);
        h.core.send_message(&id, "continue", &[]).await.unwrap();
        let turns = h.requests_for_thread("turn/start", &id);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[1]["params"]["cwd"], *expected);
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_directory_independent_start_with_wrong_cwd_cannot_be_replayed() {
    let (mut h, root) = harness("wrong_effective_cwd").await;
    h.set_root(&root).await;
    let target = ConversationTarget::NewIndependent;
    let input = independent_input();
    h.core.save_draft(&target, input.clone()).await.unwrap();
    for restarted in [false, true] {
        if restarted {
            h.restart("complete").await;
        }
        let error = h
            .core
            .start_thread(&target, input.clone())
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::START_UNCERTAIN);
        assert_eq!(h.count_rpc("thread/start"), 1);
        assert_eq!(h.count_rpc("turn/start"), 0);
        assert_eq!(h.count_rpc("thread/delete"), 0);
    }
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn independent_start_roots_reject_an_extra_folder() {
    check_unconfirmed_roots("start_extra_root").await;
}

#[tokio::test]
async fn independent_start_roots_reject_a_replacement_folder() {
    check_unconfirmed_roots("start_replaced_root").await;
}

async fn check_unconfirmed_roots(scenario: &str) {
    use relay_lib::core::model::FirstDelivery;

    let (mut h, root) = harness(scenario).await;
    h.set_root(&root).await;
    let target = ConversationTarget::NewIndependent;
    let input = independent_input();
    let saved = h.core.save_draft(&target, input.clone()).await.unwrap();
    for restarted in [false, true] {
        if restarted {
            // A fresh process with a correct server must not replay this start.
            h.restart("complete").await;
        }
        let result = h
            .core
            .start_draft(&target, input.clone(), saved.revision)
            .await;
        assert_eq!(h.count_rpc("turn/start"), 0);
        assert_eq!(result.unwrap_err().code, codes::START_UNCERTAIN);
        let draft = h.core.get_draft(&target).await.unwrap().unwrap();
        assert_eq!(draft.input, input);
        assert_eq!(draft.revision, saved.revision);
        let recovery = draft.recovery.unwrap();
        assert_eq!(recovery.phase, FirstDelivery::Starting);
        assert!(!recovery.can_retry);
        assert!(recovery.thread_id.is_none());
        let sessions = h
            .core
            .list_sessions(SessionScope::Independent, true)
            .await
            .unwrap();
        assert!(sessions.is_empty());
        let requests = h.request_messages("thread/start");
        assert_eq!(requests.len(), 1);
        let params = &requests[0]["params"];
        let location = h.core.resolve_target(&target).unwrap().unwrap();
        assert_eq!(params["cwd"], location.cwd);
        assert_eq!(
            params["runtimeWorkspaceRoots"],
            serde_json::json!([location.cwd])
        );
        assert_eq!(h.count_rpc("thread/delete"), 0);
    }
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn independent_start_roots_accept_legacy_single_root_replies() {
    for scenario in ["start_omitted_roots", "drop_runtime_roots"] {
        let (h, root) = harness(scenario).await;
        h.set_root(&root).await;
        let target = ConversationTarget::NewIndependent;
        let draft = h
            .core
            .save_draft(&target, independent_input())
            .await
            .unwrap();
        let first = h
            .core
            .start_draft(&target, draft.input, draft.revision)
            .await
            .unwrap();
        wait_for_idle_and_empty_queue(&h.core, &first.thread_id).await;
        let session = ConversationTarget::session(&first.thread_id);
        let location = h.core.resolve_target(&session).unwrap().unwrap();
        assert!(h.core.get_draft(&target).await.unwrap().is_none());
        assert_eq!(h.count_rpc("thread/start"), 1);
        assert_eq!(h.count_rpc("turn/start"), 1);
        let turn = &h.last_turn_start()["message"]["params"];
        assert_eq!(turn["cwd"], location.cwd);
        assert_eq!(
            turn["runtimeWorkspaceRoots"],
            serde_json::json!([location.cwd])
        );
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_start_omits_extra_that_goes_offline_during_initialization() {
    let (h, path) = harness("paused_cwd").await;
    let project = add_project(&h.core, &path).await;
    let project = add_extra_folder(&h, &project, false).await;
    let target = ConversationTarget::project(project.id);
    let state = h._dir.path().join("state");
    std::fs::write(state.join("pause"), "initialize").unwrap();
    let offline = async {
        wait_for_pause(&state).await;
        std::fs::rename(&project.folders[1].path, h._dir.path().join("offline")).unwrap();
        std::fs::write(state.join("release"), "").unwrap();
    };
    let (result, ()) = tokio::join!(h.core.start_thread(&target, message("first")), offline);
    result.unwrap();
    for method in ["thread/start", "turn/start"] {
        let request = h.request_messages(method).pop().unwrap();
        assert_eq!(
            request["params"]["runtimeWorkspaceRoots"],
            serde_json::json!([project.folders[0].path])
        );
    }
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_codex_default_requires_new_runtime_after_an_idle_primary_switch() {
    for queued in [false, true] {
        let (h, path) = harness("folder_defaults").await;
        let project = add_project(&h.core, &path).await;
        let project = add_extra_folder(&h, &project, false).await;
        let hold = h._dir.path().join("state/hold");
        if queued {
            std::fs::write(&hold, "").unwrap();
        }
        let mut events = h.core.subscribe_events();
        let first = h
            .core
            .start_thread(&ConversationTarget::project(project.id), message("first"))
            .await
            .unwrap();
        assert_eq!(first.options.approval_preset, ApprovalPreset::CodexDefault);
        assert_eq!(
            first.codex_approval_preset,
            Some(ApprovalPreset::WorkspaceWrite)
        );
        let id = &first.thread_id;
        let target = ConversationTarget::session(id);
        let draft = message("manual");
        h.core.save_draft(&target, draft.clone()).await.unwrap();
        if queued {
            let row = h
                .core
                .queue_message(id, "still queued", &[], "turn-1")
                .await
                .unwrap();
            assert_eq!(
                h.core
                    .update_project_settings(edit_folders(&project, 1))
                    .await
                    .unwrap_err()
                    .code,
                codes::PROJECT_BUSY
            );
            assert_eq!(
                h.core.open_thread(id).await.unwrap().queue,
                vec![row.clone()]
            );
            h.core.remove_queue_item(id, row.id).await.unwrap();
            std::fs::remove_file(&hold).unwrap();
            h.core.interrupt_thread(id).await.unwrap();
            wait_for_status(&mut events, id, ThreadLifecycleStatus::Interrupted).await;
        } else {
            wait_for_idle_and_empty_queue(&h.core, id).await;
        }
        h.core
            .update_project_settings(edit_folders(&project, 1))
            .await
            .unwrap();
        let err = h.core.send_message(id, "manual", &[]).await.unwrap_err();
        assert_eq!(err.code, codes::PROJECT_REOPEN_REQUIRED);
        assert_eq!(h.count_rpc("turn/start"), 1);
        assert_eq!(
            h.core.get_draft(&target).await.unwrap().unwrap().input,
            draft
        );
        // Retrying the manual send must also reopen without an explicit open.
        h.core.send_message(id, "manual", &[]).await.unwrap();
        wait_for_idle_and_empty_queue(&h.core, id).await;
        assert_eq!(h.count_rpc("turn/start"), 2);
        let resume = h.request_messages("thread/resume").pop().unwrap();
        assert_eq!(resume["params"]["cwd"], project.folders[1].path);
        assert!(resume["params"].get("sandbox").is_none());
        for turn in h.request_messages("turn/start").iter().skip(1) {
            assert_eq!(turn["params"]["cwd"], project.folders[1].path);
            assert!(turn["params"].get("sandboxPolicy").is_none());
        }
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_reopen_after_primary_switch_refreshes_inherited_plan_settings() {
    let (mut h, path) = harness("folder_defaults").await;
    let project = add_project(&h.core, &path).await;
    let project = add_extra_folder(&h, &project, false).await;
    let target = ConversationTarget::project(project.id);
    let mut first = message("first");
    first.options.plan_mode = true;
    let id = h.core.start_thread(&target, first).await.unwrap().thread_id;
    wait_for_idle_and_empty_queue(&h.core, &id).await;
    h.core
        .update_project_settings(edit_folders(&project, 1))
        .await
        .unwrap();
    h.restart("folder_defaults").await;
    let reopened = h.core.open_thread(&id).await.unwrap();
    assert_eq!(reopened.options.model, None);
    assert_eq!(reopened.options.thinking, None);
    h.core.send_message(&id, "next", &[]).await.unwrap();
    let next = h.last_turn_start();
    let params = &next["message"]["params"];
    assert_eq!(params["cwd"], project.folders[1].path);
    assert_eq!(
        params["collaborationMode"]["settings"]["model"],
        "gpt-5-mini"
    );
    assert_eq!(
        params["collaborationMode"]["settings"]["reasoning_effort"],
        "xhigh"
    );
    assert_eq!(reopened.effective_model.as_deref(), Some("gpt-5-mini"));
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_config_failure_keeps_history_readable_and_retries_before_sending() {
    let (mut h, path) = harness("folder_defaults").await;
    let project = add_project(&h.core, &path).await;
    let target = ConversationTarget::project(project.id);
    let id = h
        .core
        .start_thread(&target, message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_idle_and_empty_queue(&h.core, &id).await;
    add_extra_folder(&h, &project, true).await;
    h.restart("folder_defaults").await;
    let offline = h._dir.path().join("state/no-config");
    std::fs::write(&offline, "").unwrap();
    let history = h.core.open_thread(&id).await.unwrap();
    assert!(!history.items.is_empty());
    assert!(h.core.send_message(&id, "retry", &[]).await.is_err());
    assert_eq!(h.count_rpc("turn/start"), 1);
    std::fs::remove_file(offline).unwrap();
    h.core.send_message(&id, "retry", &[]).await.unwrap();
    assert_eq!(
        h.last_turn_start()["message"]["params"]["model"],
        "gpt-5-mini"
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_manual_send_protects_primary_during_image_lookup() {
    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let project = add_extra_folder(&h, &project, false).await;
    let mut input = message("first");
    input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
    let first = h
        .core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap();
    let id = first.thread_id;
    wait_for_idle_and_empty_queue(&h.core, &id).await;
    let state = h._dir.path().join("state");
    std::fs::write(state.join("pause-models"), "").unwrap();
    let images = [relay_lib::core::model::Attachment {
        id: "image".into(),
        path: path.join("image.png").display().to_string(),
        ..Default::default()
    }];
    std::fs::write(&images[0].path, b"fixture").unwrap();
    let send = h.core.send_message(&id, "image", &images);
    let change = async {
        wait_for_rpc(&h, "model/list").await;
        assert_eq!(
            h.core
                .update_project_settings(edit_folders(&project, 1))
                .await
                .unwrap_err()
                .code,
            codes::PROJECT_BUSY
        );
        std::fs::write(state.join("release"), "").unwrap();
    };
    let (result, ()) = tokio::join!(send, change);
    result.unwrap();
    wait_for_idle_and_empty_queue(&h.core, &id).await;
    let changed = switch_primary(&h, &project).await;
    let error = h
        .core
        .send_message(&id, "image", &images)
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::IMAGES_UNSUPPORTED);
    assert_eq!(h.count_rpc("turn/start"), 2);
    h.core.send_message(&id, "text", &[]).await.unwrap();
    let turn = h.last_turn_start();
    let params = &turn["message"]["params"];
    assert_eq!(params["cwd"], changed.folders[1].path);
    assert_eq!(params["model"], "gpt-5-mini");
    assert_eq!(params["effort"], "xhigh");
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_primary_switch_refreshes_inherited_plan_settings_only() {
    for (model, effort) in [
        (None, None),
        (Some("gpt-5"), None),
        (None, Some("low")),
        (Some("gpt-5"), Some("high")),
    ] {
        let (h, path) = harness("complete").await;
        let project = add_project(&h.core, &path).await;
        let mut input = message("first plan");
        input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::ReadOnly));
        input.options.plan_mode = true;
        input.options.model = model.map(str::to_owned);
        input.options.thinking = effort.map(str::to_owned);
        let first = h
            .core
            .start_thread(&ConversationTarget::project(project.id), input)
            .await
            .unwrap();
        let id = &first.thread_id;
        wait_for_idle_and_empty_queue(&h.core, id).await;
        let changed = add_extra_folder(&h, &project, true).await;
        h.core.send_message(id, "next plan", &[]).await.unwrap();
        let turn = h.last_turn_start();
        let params = &turn["message"]["params"];
        assert_eq!(params["cwd"], changed.folders[1].path);
        let settings = &params["collaborationMode"]["settings"];
        assert_eq!(settings["model"], model.unwrap_or("gpt-5-mini"));
        let inherited = if model.is_some() { "medium" } else { "xhigh" };
        assert_eq!(settings["reasoning_effort"], effort.unwrap_or(inherited));
        assert_eq!(params["effort"], settings["reasoning_effort"]);
        wait_for_idle_and_empty_queue(&h.core, id).await;
        let snapshot = h.core.open_thread(id).await.unwrap();
        assert_eq!(snapshot.options, first.options);
        assert_eq!(
            snapshot.project_cwd.as_ref(),
            Some(&changed.folders[1].path)
        );
        assert_eq!(
            snapshot.effective_model.as_deref(),
            settings["model"].as_str()
        );
        assert_eq!(
            snapshot.effective_reasoning_effort.as_deref(),
            settings["reasoning_effort"].as_str()
        );
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn project_changes_wait_for_the_active_and_queued_turns() {
    use std::fs;
    let (h, project_dir) = harness("steer_complete").await;
    let core = &h.core;
    let project = add_project(core, &project_dir).await;
    let primary = project.folders[0].path.clone();
    let saved = add_extra_folder(&h, &project, false).await;
    let extra = saved.folders[1].path.clone();
    let third_dir = h._dir.path().join("third");
    fs::create_dir(&third_dir).unwrap();
    let third = normalized_dir(&third_dir);
    let extra_id = saved.folders[1].id.clone();

    let mut events = core.subscribe_events();
    let snapshot = core
        .start_thread(
            &ConversationTarget::project(project.id),
            DraftInput {
                text: "first held turn".into(),
                options: DraftOptions {
                    approval_preset: Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite)),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    assert_eq!(snapshot.folder_revision, Some(2));
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Running).await;
    let initial = &h.requests_for_thread("turn/start", &thread_id)[0]["params"];
    assert_eq!(initial["cwd"], primary);
    assert_eq!(
        initial["runtimeWorkspaceRoots"],
        serde_json::json!([primary, extra])
    );
    core.queue_message(&thread_id, "queued after live change", &[], "turn-1")
        .await
        .unwrap();

    // Change the primary and add a third folder while the first turn is active.
    let edit = ProjectSettingsUpdate {
        project_id: project.id,
        display_name: project.display_name.clone(),
        expected_folder_revision: 2,
        folders: vec![
            folder_edit(Some(&project.primary_folder_id), primary.clone(), false),
            folder_edit(Some(&extra_id), extra.clone(), true),
            folder_edit(None, third.clone(), false),
        ],
    };
    assert_eq!(
        core.update_project_settings(edit.clone())
            .await
            .unwrap_err()
            .code,
        codes::PROJECT_BUSY
    );
    let mut options = snapshot.options;
    options.thinking = Some("high".into());
    core.set_thread_options(&thread_id, options).await.unwrap();
    assert_eq!(h.requests_for_thread("turn/start", &thread_id).len(), 1);
    // Steer stays inside the active turn and does not carry new roots.
    core.steer_message(&thread_id, "steer active", &[], "turn-1")
        .await
        .unwrap();
    let steer = h
        .requests_for_thread("turn/steer", &thread_id)
        .pop()
        .unwrap();
    assert_eq!(steer["params"]["expectedTurnId"], "turn-1");
    assert!(steer["params"].get("runtimeWorkspaceRoots").is_none());

    // The busy guard rejected the root change. No confirmation is needed.
    let turns = wait_for_turn_requests(&h, &thread_id, 2).await;
    let queued = &turns[1]["params"];
    assert_eq!(queued["cwd"], primary);
    assert_eq!(queued["effort"], "high");
    assert_eq!(
        queued["runtimeWorkspaceRoots"],
        serde_json::json!([primary, extra])
    );
    assert_eq!(
        queued["sandboxPolicy"]["writableRoots"],
        serde_json::json!([primary, extra])
    );
    assert!(
        queued["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains("queued after live change")
    );
    wait_for_idle_and_empty_queue(core, &thread_id).await;
    let snapshot = core.open_thread(&thread_id).await.unwrap();
    assert_eq!(snapshot.folder_revision, Some(2));
    let changed = core.update_project_settings(edit).await.unwrap();
    assert_eq!(changed.folder_revision, 3);

    // Removing a folder narrows authorization on the following manual turn.
    core.update_project_settings(ProjectSettingsUpdate {
        project_id: project.id,
        display_name: project.display_name.clone(),
        expected_folder_revision: 3,
        folders: vec![
            folder_edit(Some(&project.primary_folder_id), primary.clone(), false),
            folder_edit(Some(&extra_id), extra.clone(), true),
        ],
    })
    .await
    .unwrap();
    core.send_message(&thread_id, "after third removed", &[])
        .await
        .unwrap();
    let turns = wait_for_turn_requests(&h, &thread_id, 3).await;
    let narrowed = &turns[2]["params"];
    assert_eq!(narrowed["cwd"], extra);
    assert_eq!(
        narrowed["runtimeWorkspaceRoots"],
        serde_json::json!([primary, extra])
    );
    assert_eq!(
        narrowed["sandboxPolicy"]["writableRoots"],
        serde_json::json!([primary, extra])
    );
    wait_for_idle_and_empty_queue(core, &thread_id).await;

    // Removing the former primary excludes it too and leaves the disk folder alone.
    let final_project = core
        .update_project_settings(ProjectSettingsUpdate {
            project_id: project.id,
            display_name: project.display_name.clone(),
            expected_folder_revision: 4,
            folders: vec![folder_edit(Some(&extra_id), extra.clone(), true)],
        })
        .await
        .unwrap();
    assert_eq!(final_project.folder_revision, 5);
    core.send_message(&thread_id, "after old primary removed", &[])
        .await
        .unwrap();
    let turns = wait_for_turn_requests(&h, &thread_id, 4).await;
    let final_turn = &turns[3]["params"];
    assert_eq!(final_turn["cwd"], extra);
    assert_eq!(
        final_turn["runtimeWorkspaceRoots"],
        serde_json::json!([extra])
    );
    assert_eq!(
        final_turn["sandboxPolicy"]["writableRoots"],
        serde_json::json!([extra])
    );
    wait_for_idle_and_empty_queue(core, &thread_id).await;
    assert!(Path::new(&primary).is_dir());
    assert!(Path::new(&third).is_dir());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn missing_primary_blocks_queue_delivery_and_preserves_queue_until_relocation() {
    use std::fs;
    let (h, project_dir) = harness("slow_plan").await;
    let core = &h.core;
    let project = add_project(core, &project_dir).await;
    let primary = project.folders[0].path.clone();
    let saved = add_extra_folder(&h, &project, false).await;
    let extra = saved.folders[1].path.clone();
    let extra_id = saved.folders[1].id.clone();

    fs::write(h._dir.path().join("state/release-cwd"), "").unwrap();
    let mut events = core.subscribe_events();
    let snapshot = core
        .start_thread(
            &ConversationTarget::project(project.id),
            DraftInput {
                text: "first turn".into(),
                options: DraftOptions {
                    approval_preset: Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite)),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let thread_id = snapshot.thread_id.clone();
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Running).await;
    core.queue_message(&thread_id, "keep this queued", &[], "turn-1")
        .await
        .unwrap();

    let parked = h._dir.path().join("primary-parked");
    fs::rename(&primary, &parked).unwrap();
    fs::write(h._dir.path().join("state").join("release-turn"), "").unwrap();
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Error).await;
    assert_eq!(h.requests_for_thread("turn/start", &thread_id).len(), 1);
    let snapshot = core.open_thread(&thread_id).await.unwrap();
    assert_eq!(snapshot.queue.len(), 1);
    assert_eq!(snapshot.queue[0].text, "keep this queued");
    assert!(snapshot.last_error.is_some());

    // Relocating the primary recovers execution and later delivers the retained queue.
    let replacement_dir = h._dir.path().join("primary-replacement");
    fs::create_dir(&replacement_dir).unwrap();
    let replacement = normalized_dir(&replacement_dir);
    core.update_project_settings(ProjectSettingsUpdate {
        project_id: project.id,
        display_name: project.display_name.clone(),
        expected_folder_revision: 2,
        folders: vec![
            folder_edit(Some(&project.primary_folder_id), replacement.clone(), true),
            folder_edit(Some(&extra_id), extra.clone(), false),
        ],
    })
    .await
    .unwrap();
    core.send_message(&thread_id, "manual after relocation", &[])
        .await
        .unwrap();
    wait_for_status(&mut events, &thread_id, ThreadLifecycleStatus::Idle).await;
    assert_eq!(h.requests_for_thread("turn/start", &thread_id).len(), 2);
    core.resume_queue(&thread_id, None).await.unwrap();
    confirm_changed_queue(core, &thread_id).await;
    let turns = wait_for_turn_requests(&h, &thread_id, 3).await;
    assert_eq!(turns[1]["params"]["cwd"], replacement);
    assert_eq!(
        turns[1]["params"]["runtimeWorkspaceRoots"],
        serde_json::json!([replacement, extra])
    );
    assert!(
        turns[1]["params"]["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains("manual after relocation")
    );
    assert_eq!(turns[2]["params"]["cwd"], replacement);
    assert_eq!(
        turns[2]["params"]["runtimeWorkspaceRoots"],
        serde_json::json!([replacement, extra])
    );
    assert!(
        turns[2]["params"]["input"][0]["text"]
            .as_str()
            .unwrap()
            .contains("keep this queued")
    );
    wait_for_idle_and_empty_queue(core, &thread_id).await;
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn codex_without_multi_root_capability_reports_clear_limit_and_preserves_session() {
    let (mut h, project_dir) = harness("drop_runtime_roots").await;
    let project = add_project(&h.core, &project_dir).await;
    let primary = project.folders[0].path.clone();
    let mut events = h.core.subscribe_events();
    let single = h
        .core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("single root still works"),
        )
        .await
        .unwrap();
    wait_for_status(&mut events, &single.thread_id, ThreadLifecycleStatus::Idle).await;

    let saved = add_extra_folder(&h, &project, false).await;
    let extra = saved.folders[1].path.clone();
    let target = ConversationTarget::session(&single.thread_id);
    let input = message("keep my draft");
    h.core.save_draft(&target, input.clone()).await.unwrap();
    let error = h
        .core
        .send_message(&single.thread_id, &input.text, &[])
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::PROJECT_MULTI_ROOT_UNSUPPORTED);
    assert_eq!(h.count_rpc("turn/start"), 1);
    assert_eq!(
        h.core.get_draft(&target).await.unwrap().unwrap().input,
        input
    );
    h.restart("drop_runtime_roots").await;

    let error = h.core.fork_thread(&single.thread_id).await.unwrap_err();
    assert_eq!(error.code, codes::PROJECT_MULTI_ROOT_UNSUPPORTED);
    assert_eq!(h.count_rpc("thread/delete"), 1);
    assert!(
        h.requests_for_thread("thread/delete", &single.thread_id)
            .is_empty()
    );

    let error = h.core.open_thread(&single.thread_id).await.unwrap_err();
    assert_eq!(error.code, codes::PROJECT_MULTI_ROOT_UNSUPPORTED);
    assert!(h.core.visible_session(&single.thread_id).is_ok());
    assert_eq!(
        h.core
            .resolve_target(&ConversationTarget::session(&single.thread_id))
            .unwrap()
            .unwrap()
            .roots,
        vec![primary, extra]
    );

    h.core
        .save_draft(
            &ConversationTarget::project(project.id),
            message("new multi-root draft"),
        )
        .await
        .unwrap();
    let error = h
        .core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("cannot start unsupported multi-root"),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::PROJECT_MULTI_ROOT_UNSUPPORTED);
    let draft = h
        .core
        .get_draft(&ConversationTarget::project(project.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(draft.input.text, "new multi-root draft");
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn only_accepted_user_submissions_change_send_time() {
    let (h, path) = harness("hold_first").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    let sent = || core.visible_session(&id).unwrap().last_sent_at.unwrap();
    let first = sent();
    core.rename_thread(&id, "New title").await.unwrap();
    core.open_thread(&id).await.unwrap();
    assert!(
        core.steer_message(&id, "stale", &[], "old-turn")
            .await
            .is_err()
    );
    assert_eq!(sent(), first);
    tokio::time::sleep(Duration::from_millis(20)).await;
    core.steer_message(&id, "new direction", &[], "turn-1")
        .await
        .unwrap();
    let steered = sent();
    assert!(steered > first);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let queued = core
        .queue_message(&id, "later", &[], "turn-1")
        .await
        .unwrap();
    assert!(queued.created_at > steered);
    assert_eq!(sent(), queued.created_at);
    let mut events = core.subscribe_events();
    tokio::time::sleep(Duration::from_millis(20)).await;
    interrupt_and_resume(core, &id).await;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    assert_eq!(h.request_messages("turn/start").len(), 2);
    assert_eq!(sent(), queued.created_at);
    core.send_message(&id, "last", &[]).await.unwrap();
    let last = sent();
    assert!(last > queued.created_at);
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    assert_eq!(sent(), last);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn pending_local_restore_survives_a_delayed_live_archive_notification() {
    let (h, _, id) = closed_thread("archive_events").await;
    let core = &h.core;
    core.open_thread(&id).await.unwrap();
    let state = h._dir.path().join("state");
    let file = state.join(format!("{id}.json"));
    let read =
        || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).unwrap();
    // The archive event predates an explicit local restore still awaiting a reply.
    relay_lib::store::Store::open(&h._dir.path().join("relay.sqlite"))
        .unwrap()
        .set_session_archived(&id, None)
        .unwrap();
    let mut thread = read();
    thread["archived"] = true.into();
    std::fs::write(&file, thread.to_string()).unwrap();
    std::fs::write(state.join("pause-restore"), "").unwrap();
    let boot_core = core.clone();
    let boot = tokio::spawn(async move { boot_core.bootstrap().await });
    tokio::time::timeout(Duration::from_secs(4), async {
        while !state.join("restore-started").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    // Keep the earlier archive event behind the rename reply until the
    // startup retry has restored the thread in the authoritative index.
    std::fs::write(state.join("hold-rename"), "").unwrap();
    let other = core.clone();
    let thread = id.clone();
    let rename = tokio::spawn(async move { other.rename_thread(&thread, "archive").await });
    tokio::time::timeout(Duration::from_secs(3), async {
        while !state.join("archive-sent").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    assert!(core.visible_session(&id).unwrap().codex_archive_pending);
    std::fs::write(state.join("release-restore"), "").unwrap();
    boot.await.unwrap();
    let reads = h.request_messages("thread/list").len();
    std::fs::write(state.join("release-rename"), "").unwrap();
    rename.await.unwrap().unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while h.request_messages("thread/list").len() == reads {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    core.resync_thread(&id).await.unwrap();
    let local = core.visible_session(&id).unwrap();
    assert!(!local.is_archived() && !local.codex_archive_pending);
    assert_eq!(read()["archived"], false);
    assert!(h.request_messages("thread/archive").is_empty());
    assert_eq!(h.request_messages("thread/unarchive").len(), 1);
    core.delete_thread_if_idle(&id).await.unwrap();
    assert!(core.visible_session(&id).is_err());
}

#[tokio::test]
async fn live_external_archive_notifications_change_visibility_and_prevent_delivery() {
    use relay_lib::core::model::SidebarChange;
    let (h, path) = harness("archive_events").await;
    let core = &h.core;
    let mut events = core.subscribe_events();
    let project = add_project(core, &path).await;
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.change_sidebar(&SidebarChange::Pin {
        thread_id: id.clone(),
        pinned: true,
    })
    .unwrap();
    for archived in [true, false] {
        let reads = h.request_messages("thread/list").len();
        // In this scenario a name request triggers an external app-server event.
        core.rename_thread(&id, if archived { "archive" } else { "restore" })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let CoreEvent::Thread { event, .. } = events.recv().await.unwrap()
                    && matches!(*event, ThreadEvent::ArchivedChanged { archived: value } if value == archived) {
                    break;
                }
            }
        }).await.unwrap();
        assert_eq!(h.request_messages("thread/list").len(), reads);
        let session = core.visible_session(&id).unwrap();
        assert_eq!(session.is_archived(), archived);
        assert!(!session.codex_archive_pending);
        assert!(session.pin_order.is_none());
        assert_eq!(
            core.list_sessions(session.scope(), false)
                .await
                .unwrap()
                .is_empty(),
            archived
        );
        if archived {
            assert_eq!(
                core.send_message(&id, "blocked", &[])
                    .await
                    .unwrap_err()
                    .code,
                codes::THREAD_NOT_READY
            );
            assert_eq!(h.request_messages("turn/start").len(), 1);
        }
    }
    assert!(h.request_messages("thread/archive").is_empty());
    assert!(h.request_messages("thread/unarchive").is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn archive_rejects_compaction_before_its_first_notification() {
    let (h, _, id) = closed_thread("paused_compact_start").await;
    let core = &h.core;
    core.open_thread(&id).await.unwrap();
    let mut events = core.subscribe_events();
    core.compact_thread(&id).await.unwrap();
    assert_eq!(
        core.archive_thread(&id).await.unwrap_err().code,
        codes::ARCHIVE_STARTING
    );
    assert!(h.request_messages("thread/archive").is_empty());
    std::fs::write(h._dir.path().join("state/release-compact"), "").unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    assert!(core.archive_thread(&id).await.unwrap().is_archived());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn startup_archive_retry_cannot_override_a_newer_restore() {
    let (h, _, id) = closed_thread("paused_archive_retry").await;
    let core = &h.core;
    let state = h._dir.path().join("state");
    let archived = core.archive_thread(&id).await.unwrap();
    assert!(archived.codex_archive_pending);
    let retry_core = h.core.clone();
    let retry = tokio::spawn(async move { retry_core.bootstrap().await });
    tokio::time::timeout(Duration::from_secs(4), async {
        while !state.join("retry-started").exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();

    // A restore cannot issue its RPC until the in-flight retry finishes.
    let restore = core.unarchive_thread(&id);
    tokio::pin!(restore);
    assert!(
        tokio::time::timeout(Duration::from_millis(150), &mut restore)
            .await
            .is_err()
    );
    assert!(h.request_messages("thread/unarchive").is_empty());
    std::fs::write(state.join("allow-retry"), "").unwrap();
    restore.await.unwrap();
    retry.await.unwrap();
    let local = core.visible_session(&id).unwrap();
    let remote: serde_json::Value =
        serde_json::from_slice(&std::fs::read(state.join(format!("{id}.json"))).unwrap()).unwrap();
    assert!(!local.is_archived());
    assert!(!local.codex_archive_pending);
    assert_eq!(remote["archived"], false);
}

#[tokio::test]
async fn independent_history_preserves_reading_state_even_without_a_working_directory() {
    use relay_lib::core::model::{DirectorySource, ItemPosition, ReadingState, Session};
    use relay_lib::store::Store;
    use std::fs;

    let (h, path) = harness("complete").await;
    let store = Store::open(&h._dir.path().join("relay.sqlite")).unwrap();
    let dir = store
        .register_directory(path.to_str().unwrap(), DirectorySource::Relay)
        .unwrap();
    let location = store.directory_location(dir.id).unwrap();
    fs::remove_dir(&path).unwrap();
    for (id, archived) in [("solo", false), ("old-solo", true)] {
        let mut session = Session::new(id.into(), &location, ThreadOptions::default(), 1);
        session.archived_at = archived.then_some(10);
        session.pin_order = (!archived).then_some(1);
        session.last_sent_at = Some(4);
        session.last_opened_at = Some(5);
        session.reading_state = Some(ReadingState {
            anchor: Some(ItemPosition {
                turn_id: "t".into(),
                item_id: "a".into(),
            }),
            anchor_index: Some(0),
            offset: 17,
            at_bottom: false,
            last_read: None,
            manual_unread: true,
            auto_unread: false,
            first_unread: Some(ItemPosition {
                turn_id: "t".into(),
                item_id: "a".into(),
            }),
        });
        store.insert_session(&session).unwrap();
        let data = serde_json::json!({
            "id": id, "sessionId": id, "cwd": dir.path, "archived": archived,
            "preview": "solo", "createdAt": 1, "updatedAt": 2, "status":{"type":"idle"},
            "turns": [{"id":"t", "status":"completed", "items":[
                {"id":"a", "type":"agentMessage", "text":"独立会话"}
            ]}]
        });
        fs::write(
            h._dir.path().join(format!("state/{id}.json")),
            data.to_string(),
        )
        .unwrap();
        let history = h.core.read_history(id).await.unwrap();
        assert_eq!(history.thread_id, id);
        assert_eq!(history.fragments()[0].display, "独立会话");
        if archived {
            assert_eq!(
                h.core.read_archived_thread(id).await.unwrap().items,
                history.items
            );
        }
        assert_eq!(h.core.visible_session(id).unwrap(), session);
    }
    let log = h._dir.path().join("fake-codex.jsonl");
    let before = fs::read_to_string(&log).unwrap();
    assert!(!before.contains("thread/resume") && !before.contains("turn/start"));
    store.set_session_missing("solo", true).unwrap();
    assert_eq!(
        h.core.read_history("solo").await.unwrap_err().code,
        codes::SESSION_NOT_FOUND
    );
    assert_eq!(fs::read_to_string(log).unwrap(), before);
    assert!(!path.exists());
}

#[tokio::test]
async fn history_pages_without_opening_and_rejects_gaps_and_invisible_sessions() {
    use serde_json::json;
    use std::fs;
    let (harness, project_dir) = harness("complete").await;
    let core = &harness.core;
    let project = add_project(core, &project_dir).await;
    let mut events = core.subscribe_events();
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("start"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    core.shutdown().await.unwrap();
    let log = harness._dir.path().join("fake-codex.jsonl");
    let path = harness._dir.path().join("state").join(format!("{id}.json"));
    let mut thread: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let snapshot_before = core.get_settings().await.unwrap();
    let mut events = core.subscribe_events();
    let before = fs::read_to_string(&log).unwrap();
    assert_eq!(
        core.read_history("other-cli").await.unwrap_err().code,
        codes::SESSION_NOT_FOUND
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), before);

    thread["turns"] = json!([]);
    fs::write(&path, thread.to_string()).unwrap();
    assert!(core.read_history(&id).await.unwrap().items.is_empty());
    let count = 1025;
    let turns: Vec<_> = (0..count)
        .map(|i| {
            let item =
                json!({"type":"agentMessage","id":format!("a{i}"),"text":format!("会议纪要 {i}")});
            json!({"id":format!("t{i}"),"status":"completed","items":[
            {"type":"userMessage","id":format!("u{i}"),"content":[{"type":"text","text":"hi"}]},
            item,item]})
        })
        .collect();
    thread["turns"] = json!(turns);
    fs::write(&path, thread.to_string()).unwrap();
    let loaded = core.read_history(&id).await.unwrap();
    assert_eq!(loaded.turns.len(), count);
    assert_eq!(loaded.items.len(), count * 2);
    for (i, item) in loaded.items.iter().enumerate() {
        assert_eq!(item.turn_id.as_ref().unwrap(), &format!("t{}", i / 2));
    }
    assert_eq!(loaded.fragments().last().unwrap().display, "会议纪要 1024");
    assert_eq!(core.get_settings().await.unwrap(), snapshot_before);
    assert!(matches!(
        events.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    let calls = fs::read_to_string(&log).unwrap();
    for line in calls[before.len()..].lines() {
        let entry: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Some(method) = entry["message"]["method"].as_str() {
            assert!(
                matches!(
                    method,
                    "initialize" | "initialized" | "thread/read" | "thread/turns/list"
                ),
                "{method}"
            );
        }
    }
    core.archive_thread(&id).await.unwrap();
    assert_eq!(
        core.read_archived_thread(&id).await.unwrap().items,
        loaded.items
    );
    thread["archived"] = true.into();
    thread["turns"].as_array_mut().unwrap().truncate(40);
    for mode in ["missing", "empty", "cycle", "failure", "shrinking"] {
        thread["historyTest"] = mode.into();
        fs::write(&path, thread.to_string()).unwrap();
        assert_eq!(
            core.read_history(&id).await.unwrap_err().code,
            codes::HISTORY_INCOMPLETE,
            "{mode}"
        );
    }
    thread["turns"].as_array_mut().unwrap().truncate(1);
    thread["historyMode"] = "paginated".into();
    for mode in [
        "deferred",
        "unsupported",
        "partial",
        "changed",
        "wrong_probe",
        "empty_probe",
        "wrong_anchor",
        "missing_anchor",
        "empty_continuation",
        "slow",
    ] {
        thread["historyTest"] = mode.into();
        fs::write(&path, thread.to_string()).unwrap();
        match mode {
            "partial" => assert_eq!(
                core.read_history(&id).await.unwrap().items,
                loaded.items[..2]
            ),
            "slow" => {
                let core = core.clone();
                let thread_id = id.clone();
                let before = fs::read_to_string(&log).unwrap().len();
                let task = tokio::spawn(async move { core.read_history(&thread_id).await });
                tokio::time::timeout(Duration::from_secs(4), async {
                    while !fs::read_to_string(&log).unwrap()[before..].contains("thread/turns/list")
                    {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
                task.abort();
                assert!(task.await.unwrap_err().is_cancelled());
            }
            _ => assert_eq!(
                core.read_history(&id).await.unwrap_err().code,
                codes::HISTORY_INCOMPLETE,
                "{mode}"
            ),
        }
    }
    core.remove_project(project.id).await.unwrap();
    assert_eq!(
        core.read_history(&id).await.unwrap_err().code,
        codes::SESSION_NOT_FOUND
    );
}

async fn wait_for_history_input(events: &mut broadcast::Receiver<CoreEvent>, id: &str, body: &str) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let CoreEvent::Thread {
                thread_id, event, ..
            } = events.recv().await.unwrap()
                && thread_id == id
                && let ThreadEvent::TimelineItemUpsert { item } = *event
                && matches!(item.kind, TimelineItemKind::UserMessage { text, .. } if text == body)
            {
                break;
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn history_waits_for_every_acknowledged_steer_in_cached_and_paged_turns() {
    use std::fs;
    for (scenario, paged) in [("history_steer", false), ("history_steer_paginated", true)] {
        let (h, dir) = harness(scenario).await;
        let project = add_project(&h.core, &dir).await;
        let mut events = h.core.subscribe_events();
        let state = h._dir.path().join("state");
        if !paged {
            fs::write(state.join("hold"), "").unwrap();
        }
        let id = h
            .core
            .start_thread(
                &ConversationTarget::project(project.id),
                message(if paged { "before" } else { "original" }),
            )
            .await
            .unwrap()
            .thread_id;
        let turn = if paged {
            wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
            h.core.shutdown().await.unwrap();
            h.core.open_thread(&id).await.unwrap();
            fs::write(state.join("hold"), "").unwrap();
            h.core.send_message(&id, "original", &[]).await.unwrap();
            "turn-2"
        } else {
            "turn-1"
        };
        events = h.core.subscribe_events();
        let before = h.core.read_history(&id).await.unwrap();
        h.core
            .steer_message(&id, "first steer", &[], turn)
            .await
            .unwrap();
        assert!(
            fs::read_to_string(state.join(format!("{id}.json")))
                .unwrap()
                .contains("first steer")
        );
        assert_eq!(
            h.core.read_history(&id).await.unwrap_err().code,
            codes::HISTORY_INCOMPLETE
        );
        h.core
            .steer_message(&id, "second steer", &[], turn)
            .await
            .unwrap();
        wait_for_history_input(&mut events, &id, "first steer").await;
        assert_eq!(
            h.core.read_history(&id).await.unwrap_err().code,
            codes::HISTORY_INCOMPLETE
        );
        fs::write(state.join("release-steer"), "").unwrap();
        wait_for_history_input(&mut events, &id, "second steer").await;
        let after = h.core.read_history(&id).await.unwrap();
        assert_eq!(before.fragments().last().unwrap().display, "original");
        assert_eq!(
            after
                .fragments()
                .iter()
                .filter(|f| f.turn_id == turn)
                .map(|f| f.display.as_str())
                .collect::<Vec<_>>(),
            ["original", "first steer", "second steer"]
        );
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn history_completion_requires_all_acknowledged_inputs_in_turn_order() {
    use std::fs;
    for delayed in [true, false] {
        let (h, dir) = harness(if delayed {
            "history_lagging_completion"
        } else {
            "history_full_completion"
        })
        .await;
        let project = add_project(&h.core, &dir).await;
        let mut events = h.core.subscribe_events();
        let state = h._dir.path().join("state");
        fs::write(state.join("hold"), "").unwrap();
        let id = h
            .core
            .start_thread(
                &ConversationTarget::project(project.id),
                message("original"),
            )
            .await
            .unwrap()
            .thread_id;
        h.core
            .steer_message(&id, "accepted steer", &[], "turn-1")
            .await
            .unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        if delayed {
            assert_eq!(
                h.core.read_history(&id).await.unwrap_err().code,
                codes::HISTORY_INCOMPLETE
            );
            h.core.resync_thread(&id).await.unwrap();
            assert_eq!(
                h.core.read_history(&id).await.unwrap_err().code,
                codes::HISTORY_INCOMPLETE
            );
            h.core.shutdown().await.unwrap();
            assert_eq!(
                h.core.read_history(&id).await.unwrap_err().code,
                codes::HISTORY_INCOMPLETE
            );
            h.core.archive_thread(&id).await.unwrap();
            assert_eq!(
                h.core.read_archived_thread(&id).await.unwrap_err().code,
                codes::HISTORY_INCOMPLETE
            );
            let file = state.join(format!("{id}.json"));
            let mut saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let steer =
                serde_json::from_slice(&fs::read(state.join("delayed-input")).unwrap()).unwrap();
            saved["turns"][0]["items"]
                .as_array_mut()
                .unwrap()
                .insert(1, steer);
            fs::write(file, serde_json::to_vec(&saved).unwrap()).unwrap();
        }
        for _ in 0..2 {
            let snapshot = h.core.read_history(&id).await.unwrap();
            assert_eq!(
                snapshot
                    .fragments()
                    .iter()
                    .map(|f| f.display.as_str())
                    .collect::<Vec<_>>(),
                ["original", "accepted steer", "reply"]
            );
            h.core.shutdown().await.unwrap();
        }
    }
}

#[tokio::test]
async fn history_prefers_late_envelope_start_and_dates_temporary_plan_from_turn() {
    let (h, dir) = harness("history_timing").await;
    let project = add_project(&h.core, &dir).await;
    std::fs::write(h._dir.path().join("state/hold"), "").unwrap();
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("original"),
        )
        .await
        .unwrap()
        .thread_id;
    h.core
        .steer_message(&id, "accepted steer", &[], "turn-1")
        .await
        .unwrap();
    wait_for_history_input(&mut events, &id, "accepted steer").await;
    let history = h.core.read_history(&id).await.unwrap();
    let start = history.turns[0].started_at_ms.unwrap();
    assert_eq!(history.items[0].created_at, start + 456);
    let plan = history
        .items
        .iter()
        .find(|item| matches!(item.kind, TimelineItemKind::Plan { .. }))
        .unwrap();
    assert_eq!(plan.created_at, start);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_preserves_item_start_across_reopen_and_accepts_empty_item_pages() {
    use serde_json::json;
    use std::fs;
    let (h, dir) = harness("complete").await;
    let project = add_project(&h.core, &dir).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("prompt"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    h.core.shutdown().await.unwrap();
    let path = h._dir.path().join("state").join(format!("{id}.json"));
    let mut thread: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    thread["turns"][0]["startedAt"] = json!(1700000000);
    thread["turns"][0]["items"][1]["startedAtMs"] = json!(1700000123000_i64);
    fs::write(&path, thread.to_string()).unwrap();
    let cold = h.core.read_history(&id).await.unwrap();
    assert_eq!(cold.items[0].created_at, 1700000000000);
    assert_eq!(cold.items[1].created_at, 1700000123000);
    h.core.open_thread(&id).await.unwrap();
    assert_eq!(h.core.read_history(&id).await.unwrap().items, cold.items);
    h.core.shutdown().await.unwrap();
    thread["historyMode"] = json!("paginated");
    thread["historyTest"] = json!("envelope_time");
    fs::write(&path, thread.to_string()).unwrap();
    assert_eq!(
        h.core.read_history(&id).await.unwrap().items[1].created_at,
        1700000456000
    );
    thread["turns"][0]["items"] = json!([]);
    thread["historyTest"] = json!("empty_notloaded");
    fs::write(&path, thread.to_string()).unwrap();
    let empty = h.core.read_history(&id).await.unwrap();
    assert!(empty.items.is_empty());
    assert_eq!(empty.turns, cold.turns);
}

async fn wait_for_history_delta(events: &mut broadcast::Receiver<CoreEvent>, id: &str) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let CoreEvent::Thread {
                thread_id, event, ..
            } = events.recv().await.unwrap()
                && thread_id == id
                && matches!(*event, ThreadEvent::TimelineItemDelta { .. })
            {
                break;
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn history_rejects_orphan_deltas_until_storage_recovers_the_reply() {
    let (h, dir) = harness("history_orphan").await;
    let project = add_project(&h.core, &dir).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("prompt"))
        .await
        .unwrap()
        .thread_id;
    wait_for_history_delta(&mut events, &id).await;
    assert_eq!(
        h.core.read_history(&id).await.unwrap_err().code,
        codes::HISTORY_INCOMPLETE
    );
    std::fs::write(h._dir.path().join("state/continue"), "").unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let cut = h.core.read_history(&id).await.unwrap();
    assert_eq!(
        cut.fragments()
            .iter()
            .map(|f| f.display.as_str())
            .collect::<Vec<_>>(),
        ["prompt", "lost", "next"]
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_waits_for_the_acknowledged_user_item_before_exporting() {
    let (h, dir) = harness("history_unloaded_input").await;
    let project = add_project(&h.core, &dir).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("prompt"))
        .await
        .unwrap()
        .thread_id;
    assert_eq!(
        h.core.read_history(&id).await.unwrap_err().code,
        codes::HISTORY_INCOMPLETE
    );
    std::fs::write(h._dir.path().join("state/continue"), "").unwrap();
    wait_for_history_delta(&mut events, &id).await;
    let cut = h.core.read_history(&id).await.unwrap();
    assert!(cut.running);
    assert_eq!(
        cut.fragments()
            .iter()
            .map(|f| f.display.as_str())
            .collect::<Vec<_>>(),
        ["prompt", "next"]
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_checks_cached_legacy_bodies_as_strictly_as_unopened_threads() {
    use serde_json::json;
    use std::fs;
    let (h, dir) = harness("complete").await;
    let project = add_project(&h.core, &dir).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("prompt"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    h.core.shutdown().await.unwrap();
    let path = h._dir.path().join("state").join(format!("{id}.json"));
    let mut thread: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for invalid in [
        json!({"id":"t","status":"completed"}),
        json!({"id":"t","status":"completed","items":[{"type":"agentMessage","id":"a"}]}),
        json!({"id":"t","status":"completed","items":[{"type":"userMessage","id":"u"}]}),
        json!({"id":"t","status":"completed","items":[{"type":"plan","id":"p"}]}),
        json!({"id":"t","status":"completed","items":[{"type":"fileChange","id":"f","status":"completed"}]}),
    ] {
        thread["turns"][0] = invalid;
        fs::write(&path, thread.to_string()).unwrap();
        assert_eq!(
            h.core.read_history(&id).await.unwrap_err().code,
            codes::HISTORY_INCOMPLETE
        );
        h.core.open_thread(&id).await.unwrap();
        assert_eq!(
            h.core.read_history(&id).await.unwrap_err().code,
            codes::HISTORY_INCOMPLETE
        );
        h.core.shutdown().await.unwrap();
    }
    thread["turns"][0] = json!({"id":"t","status":"completed","items":[]});
    fs::write(&path, thread.to_string()).unwrap();
    h.core.open_thread(&id).await.unwrap();
    let empty = h.core.read_history(&id).await.unwrap();
    assert_eq!(empty.turns.len(), 1);
    assert!(empty.items.is_empty());
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_freezes_stream_and_excludes_queue_without_a_new_rpc() {
    check_stream_history(false).await;
}

#[tokio::test]
async fn independent_history_freezes_the_first_turn_without_a_new_rpc() {
    check_stream_history(true).await;
}

async fn check_stream_history(independent: bool) {
    let (harness, project_dir) = harness("history_stream").await;
    let core = &harness.core;
    let mut input = message("question");
    let target = if independent {
        harness.set_root(&project_dir).await;
        input.submission_id = Some(uuid::Uuid::new_v4());
        core.save_draft(&ConversationTarget::NewIndependent, input.clone())
            .await
            .unwrap();
        ConversationTarget::NewIndependent
    } else {
        ConversationTarget::project(add_project(core, &project_dir).await.id)
    };
    let mut events = core.subscribe_events();
    let id = core.start_thread(&target, input).await.unwrap().thread_id;
    wait_for_history_delta(&mut events, &id).await;
    let queued = core
        .queue_message(&id, "unsent", &[], "turn-1")
        .await
        .unwrap();
    let log = harness._dir.path().join("fake-codex.jsonl");
    let before = std::fs::read_to_string(&log).unwrap();
    let snapshot = core.read_history(&id).await.unwrap();
    assert!(snapshot.running);
    assert_eq!(snapshot.turns[0].status, "inProgress");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), before);
    core.remove_queue_item(&id, queued.id).await.unwrap();
    std::fs::write(harness._dir.path().join("state/continue"), "").unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let finished = core.read_history(&id).await.unwrap();
    assert!(!finished.running);
    assert_eq!(finished.turns[0].status, "completed");
    for (snapshot, expected) in [(&snapshot, "first"), (&finished, "first second")] {
        assert_eq!(
            snapshot
                .fragments()
                .iter()
                .map(|f| f.display.as_str())
                .collect::<Vec<_>>(),
            ["question", "final plan", expected]
        );
    }
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn history_after_reopening_pages_the_compacted_prefix_and_keeps_only_the_live_version() {
    let (harness, dir) = harness("history_reopen").await;
    let core = &harness.core;
    let project = add_project(core, &dir).await;
    let mut events = core.subscribe_events();
    let id = core
        .start_thread(&ConversationTarget::project(project.id), message("before"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    assert!(matches!(
        core.send_message(&id, "/compact", &[]).await.unwrap(),
        SendOutcome::Compacted
    ));
    core.shutdown().await.unwrap();
    core.open_thread(&id).await.unwrap();
    let mut events = core.subscribe_events();
    core.send_message(&id, "after", &[]).await.unwrap();
    wait_for_history_delta(&mut events, &id).await;
    let cut = core.read_history(&id).await.unwrap();
    assert!(cut.running);
    assert_eq!(cut.turns.len(), 3);
    assert_eq!(cut.turns[1].id, "compact-2");
    assert_eq!(
        cut.fragments()
            .iter()
            .map(|f| f.display.as_str())
            .collect::<Vec<_>>(),
        ["before", "Echo: before", "after", "final plan", "first"]
    );
    core.resync_thread(&id).await.unwrap();
    // A persisted read cannot reconstruct the missing streaming delta.
    assert_eq!(
        core.read_history(&id).await.unwrap_err().code,
        codes::HISTORY_INCOMPLETE
    );
    core.shutdown().await.unwrap();
}

mod forks {
    use super::*;
    use relay_lib::core::model::{
        Attachment, ForkBoundary, ForkPoint, ItemPosition, SidebarChange,
    };

    fn point(turn: usize, item: &str, boundary: ForkBoundary) -> ForkPoint {
        ForkPoint {
            position: ItemPosition {
                turn_id: format!("turn-{turn}"),
                item_id: item.into(),
            },
            boundary,
        }
    }

    async fn project_thread(scenario: &str) -> (Harness, String) {
        let (h, path) = harness(scenario).await;
        let project = add_project(&h.core, &path).await;
        let mut events = h.core.subscribe_events();
        let id = h
            .core
            .start_thread(&ConversationTarget::project(project.id), message("first"))
            .await
            .unwrap()
            .thread_id;
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        (h, id)
    }

    #[tokio::test]
    async fn inherited_goal_waits_through_reopen_until_input_or_an_explicit_edit() {
        let (mut h, source) = project_thread("complete").await;
        h.core.set_goal(&source, "Finish later").await.unwrap();
        let fork = h.core.fork_thread(&source).await.unwrap();
        assert!(fork.goal_continuation_deferred);
        let id = &fork.thread_id;
        h.restart("complete").await;
        let reopened = h.core.open_thread(id).await.unwrap();
        assert!(reopened.goal_continuation_deferred);
        let synced = h.core.resync_thread(id).await.unwrap();
        assert!(synced.goal_continuation_deferred);
        let options = ThreadOptions {
            model: Some("gpt-5-mini".into()),
            thinking: Some("low".into()),
            ..fork.options.clone()
        };
        h.core.set_thread_options(id, options).await.unwrap();
        assert!(
            h.requests_for_thread("thread/settings/update", id)
                .is_empty()
        );
        let mut events = h.core.subscribe_events();
        h.core.send_message(id, "Continue now", &[]).await.unwrap();
        wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
        let started = h.core.open_thread(id).await.unwrap();
        assert!(!started.goal_continuation_deferred);
        h.restart("complete").await;
        assert!(
            !h.core
                .open_thread(id)
                .await
                .unwrap()
                .goal_continuation_deferred
        );
        let error = h
            .core
            .set_thread_options(id, fork.options)
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::OPTIONS_BUSY);

        let editable = h.core.fork_thread(&source).await.unwrap();
        let id = &editable.thread_id;
        h.core.set_goal(id, "Updated goal").await.unwrap();
        h.restart("complete").await;
        let updated = h.core.open_thread(id).await.unwrap();
        assert!(!updated.goal_continuation_deferred);
        assert_eq!(updated.goal.unwrap().objective, "Updated goal");
        assert!(
            !h.core
                .resync_thread(id)
                .await
                .unwrap()
                .goal_continuation_deferred
        );
        assert!(h.core.visible_session(id).unwrap().last_sent_at.is_none());
        assert!(h.requests_for_thread("turn/start", id).is_empty());
        assert_eq!(h.requests_for_thread("thread/goal/set", id).len(), 1);
        let edit = h.core.set_thread_options(id, started.options).await;
        assert_eq!(edit.unwrap_err().code, codes::OPTIONS_BUSY);

        let unused = h.core.fork_thread(&source).await.unwrap();
        assert!(unused.goal_continuation_deferred);
        h.core.delete_thread(&unused.thread_id).await.unwrap();
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn fork_goal_resume_and_set_after_clear_survive_restart_without_sending() {
        let (mut h, source) = project_thread("complete").await;
        h.core.set_goal(&source, "Original").await.unwrap();
        let paused = h.core.fork_thread(&source).await.unwrap().thread_id;
        let cleared = h.core.fork_thread(&source).await.unwrap().thread_id;
        h.core.set_goal_paused(&paused, true).await.unwrap();
        h.core.clear_goal(&cleared).await.unwrap();
        h.restart("complete").await;
        let snapshot = h.core.open_thread(&paused).await.unwrap();
        assert_eq!(snapshot.goal.unwrap().status, "paused");
        assert!(!snapshot.goal_continuation_deferred);
        assert!(h.core.open_thread(&cleared).await.unwrap().goal.is_none());
        h.core.set_goal_paused(&paused, false).await.unwrap();
        h.core.set_goal(&cleared, "Fresh").await.unwrap();
        h.restart("complete").await;
        for (id, expected) in [(&paused, "Original"), (&cleared, "Fresh")] {
            let snapshot = h.core.open_thread(id).await.unwrap();
            let goal = snapshot.goal.unwrap();
            assert_eq!(goal.objective, expected);
            assert_eq!(goal.status, "active");
            assert!(!snapshot.goal_continuation_deferred);
            assert!(h.core.visible_session(id).unwrap().last_sent_at.is_none());
            assert!(h.requests_for_thread("turn/start", id).is_empty());
        }
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn rejected_changes_and_metadata_refresh_leave_an_inherited_goal_waiting() {
        let (mut h, source) = project_thread("complete").await;
        h.core.set_goal(&source, "Inherited").await.unwrap();
        let id = h.core.fork_thread(&source).await.unwrap().thread_id;
        h.restart("refresh_goal_metadata").await;
        std::fs::write(h._dir.path().join("state/reject-goal"), "").unwrap();
        let before = h.core.open_thread(&id).await.unwrap().goal.unwrap();
        assert!(h.core.set_goal(&id, "Rejected").await.is_err());
        assert!(h.core.set_goal_paused(&id, true).await.is_err());
        assert!(h.core.set_goal_paused(&id, false).await.is_err());
        assert!(h.core.clear_goal(&id).await.is_err());
        let snapshot = h.core.open_thread(&id).await.unwrap();
        assert_eq!(snapshot.goal.as_ref(), Some(&before));
        assert!(snapshot.goal_continuation_deferred);
        let synced = h.core.resync_thread(&id).await.unwrap();
        assert_ne!(synced.goal.unwrap().updated_at, before.updated_at);
        assert!(synced.goal_continuation_deferred);
        h.restart("turn_start_error").await;
        assert!(h.core.send_message(&id, "Rejected", &[]).await.is_err());
        h.restart("complete").await;
        let reopened = h.core.open_thread(&id).await.unwrap();
        assert_eq!(reopened.goal.unwrap().objective, "Inherited");
        assert!(reopened.goal_continuation_deferred);
        assert!(h.core.visible_session(&id).unwrap().last_sent_at.is_none());
        assert_eq!(h.requests_for_thread("turn/start", &id).len(), 1);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn fork_goal_markers_are_removed_with_the_fork_and_cache_failure_does_not_retry() {
        let (mut h, source) = project_thread("complete").await;
        h.core.set_goal(&source, "Original").await.unwrap();
        let id = h.core.fork_thread(&source).await.unwrap().thread_id;
        let db = rusqlite::Connection::open(h._dir.path().join("relay.sqlite")).unwrap();
        let markers = || {
            db.query_row("SELECT count(*) FROM fork_goal_activations", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert_eq!(markers(), 0);
        h.core.set_goal(&id, "Edited").await.unwrap();
        assert_eq!(markers(), 1);
        h.core.set_goal_paused(&id, true).await.unwrap();
        h.restart("complete").await;
        h.core.delete_thread(&id).await.unwrap();
        assert_eq!(markers(), 0);

        db.execute_batch(
            "CREATE TRIGGER reject_marker BEFORE INSERT ON fork_goal_activations
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )
        .unwrap();
        let id = h.core.fork_thread(&source).await.unwrap().thread_id;
        h.core.set_goal(&id, "Still accepted").await.unwrap();
        let synced = h.core.resync_thread(&id).await.unwrap();
        assert!(!synced.goal_continuation_deferred);
        assert_eq!(synced.goal.unwrap().objective, "Still accepted");
        assert_eq!(markers(), 0);
        assert_eq!(h.requests_for_thread("thread/goal/set", &id).len(), 1);
        assert!(h.requests_for_thread("turn/start", &id).is_empty());
        db.execute_batch("DROP TRIGGER reject_marker").unwrap();
        h.core.set_goal(&id, "A later edit").await.unwrap();
        assert_eq!(markers(), 1);
        h.restart("complete").await;
        assert!(
            !h.core
                .open_thread(&id)
                .await
                .unwrap()
                .goal_continuation_deferred
        );
        assert_eq!(h.requests_for_thread("thread/goal/set", &id).len(), 2);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn checking_a_lost_first_input_releases_the_fork_goal_without_redelivery() {
        let (mut h, source) = project_thread("complete").await;
        h.core.set_goal(&source, "Inherited").await.unwrap();
        let id = h.core.fork_thread(&source).await.unwrap().thread_id;
        // The first turn is inherited. Lose the acknowledgement of turn two.
        h.restart("lost_queue_reply").await;
        let error = h.core.send_message(&id, "Start", &[]).await.unwrap_err();
        assert_eq!(error.code, codes::DELIVERY_UNCERTAIN);
        h.restart("complete").await;
        assert!(
            h.core
                .open_thread(&id)
                .await
                .unwrap()
                .goal_continuation_deferred
        );
        let receipt = h
            .core
            .delivery_receipts(&ConversationTarget::session(&id))
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            h.core
                .resolve_delivery(&receipt.client_id, ReceiptAction::Check)
                .await
                .unwrap(),
            ReceiptOutcome::Delivered
        );
        assert!(
            !h.core
                .open_thread(&id)
                .await
                .unwrap()
                .goal_continuation_deferred
        );
        h.restart("complete").await;
        assert!(
            !h.core
                .open_thread(&id)
                .await
                .unwrap()
                .goal_continuation_deferred
        );
        assert_eq!(h.requests_for_thread("turn/start", &id).len(), 1);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn reply_and_input_exclude_later_turns_and_preserve_the_source() {
        let (h, id) = project_thread("complete").await;
        let mut events = h.core.subscribe_events();
        h.core.send_message(&id, "second", &[]).await.unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        h.core.set_goal(&id, "Finish later").await.unwrap();
        h.core
            .change_sidebar(&SidebarChange::Pin {
                thread_id: id.clone(),
                pinned: true,
            })
            .unwrap();
        let original = h.core.visible_session(&id).unwrap();
        let source = ConversationTarget::session(&id);
        let draft = h
            .core
            .save_draft(&source, message("private draft"))
            .await
            .unwrap();
        let items = h.core.read_history(&id).await.unwrap().items;
        let reply = point(1, "assistant-turn-1", ForkBoundary::ThroughReply);
        let input = point(2, "user-turn-2", ForkBoundary::BeforeInput);
        for p in [reply, input] {
            let fork = h.core.fork_thread_at(&id, p.clone()).await.unwrap();
            let session = h.core.visible_session(&fork.thread_id).unwrap();
            assert_eq!(session.project_id, original.project_id);
            assert_eq!(session.forked_from.as_ref(), Some(&id));
            assert_eq!(session.fork_position.as_ref(), Some(&p.position));
            assert!(
                session.pin_order.is_none()
                    && session.last_sent_at.is_none()
                    && session.reading_state.is_none()
            );
            assert!(fork.pending_requests.is_empty() && fork.queue.is_empty());
            assert_eq!(fork.status, ThreadLifecycleStatus::Idle);
            assert_eq!(fork.goal.unwrap().objective, "Finish later");
            assert_eq!(fork.items.len(), 2);
            assert_eq!(fork.items[1].id, "assistant-turn-1");
            let carried = h
                .core
                .get_draft(&ConversationTarget::session(&fork.thread_id))
                .await
                .unwrap();
            let params = &h.requests_for_thread("thread/fork", &id).pop().unwrap()["params"];
            assert_eq!(params["deferGoalContinuation"], true);
            if p.boundary == ForkBoundary::BeforeInput {
                assert_eq!(params["beforeTurnId"], "turn-2");
                assert!(params.get("lastTurnId").is_none());
                assert_eq!(carried.unwrap().input, message("second"));
            } else {
                assert_eq!(params["lastTurnId"], "turn-1");
                assert!(params.get("beforeTurnId").is_none());
                assert!(carried.is_none());
            }
            assert!(
                !h.requests_for_thread("thread/turns/list", &fork.thread_id)
                    .is_empty()
            );
        }
        assert_eq!(h.core.visible_session(&id).unwrap(), original);
        assert_eq!(h.core.read_history(&id).await.unwrap().items, items);
        assert_eq!(h.core.get_draft(&source).await.unwrap(), Some(draft));
        assert_eq!(h.count_rpc("turn/start"), 2);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn first_input_survives_restart_in_an_empty_shared_folder_fork() {
        let (mut h, root) = harness("complete").await;
        h.set_root(&root).await;
        let mut events = h.core.subscribe_events();
        let image = h._dir.path().join("image.png");
        std::fs::write(&image, b"fixture").unwrap();
        let mut input = independent_input();
        input.attachments.push(Attachment {
            id: "a".into(),
            path: image.to_str().unwrap().into(),
            ..Default::default()
        });
        h.core
            .save_draft(&ConversationTarget::NewIndependent, input.clone())
            .await
            .unwrap();
        let source = h
            .core
            .start_thread(&ConversationTarget::NewIndependent, input.clone())
            .await
            .unwrap();
        let id = &source.thread_id;
        wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
        let location = h
            .core
            .resolve_target(&ConversationTarget::session(id))
            .unwrap()
            .unwrap();
        let file = Path::new(&location.cwd).join("keep.txt");
        std::fs::write(&file, "shared").unwrap();
        let p = point(1, "user-turn-1", ForkBoundary::BeforeInput);
        let fork = h.core.fork_thread_at(id, p.clone()).await.unwrap();
        assert!(fork.items.is_empty());
        assert_eq!(fork.directory_id, source.directory_id);
        assert!(h.core.trash_candidate(id).unwrap().is_none());
        assert!(h.core.trash_candidate(&fork.thread_id).unwrap().is_none());
        h.restart("complete").await;
        let target = ConversationTarget::session(&fork.thread_id);
        let draft = h.core.get_draft(&target).await.unwrap().unwrap();
        assert_eq!(draft.input.text, input.text);
        assert_eq!(draft.input.attachments[0].path, input.attachments[0].path);
        assert!(draft.input.submission_id.is_none());
        assert_eq!(draft.input.options, DraftOptions::default());
        assert!(
            h.core
                .open_thread(&fork.thread_id)
                .await
                .unwrap()
                .items
                .is_empty()
        );
        assert_eq!(h.count_rpc("turn/start"), 1);
        assert_eq!(h.count_rpc("thread/start"), 1);
        assert_eq!(
            h.core
                .visible_session(&fork.thread_id)
                .unwrap()
                .fork_position,
            Some(p.position)
        );
        h.core.delete_thread(&fork.thread_id).await.unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), "shared");
        assert_eq!(h.core.open_thread(id).await.unwrap().items.len(), 2);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn running_and_intermediate_messages_never_silently_widen_a_fork() {
        let (h, path) = harness("steer_complete").await;
        let project = add_project(&h.core, &path).await;
        let mut events = h.core.subscribe_events();
        let id = h
            .core
            .start_thread(&ConversationTarget::project(project.id), message("first"))
            .await
            .unwrap()
            .thread_id;
        let start = point(1, "user-turn-1", ForkBoundary::BeforeInput);
        assert_eq!(
            h.core.fork_thread_at(&id, start).await.unwrap_err().code,
            codes::FORK_BUSY
        );
        assert_eq!(
            h.core.fork_thread(&id).await.unwrap_err().code,
            codes::FORK_BUSY
        );
        assert_eq!(h.count_rpc("turn/interrupt"), 0);
        h.core
            .steer_message(&id, "clarify", &[], "turn-1")
            .await
            .unwrap();
        wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
        let steer = "user-turn-1-steer-1";
        for invalid in [
            point(1, steer, ForkBoundary::BeforeInput),
            point(1, "assistant-turn-1", ForkBoundary::BeforeInput),
            point(1, "missing", ForkBoundary::ThroughTurn),
            point(2, "user-turn-1", ForkBoundary::BeforeTurn),
        ] {
            assert_eq!(
                h.core.fork_thread_at(&id, invalid).await.unwrap_err().code,
                codes::FORK_POSITION
            );
        }
        assert_eq!(h.count_rpc("thread/fork"), 0);
        for (choice, count) in [
            (ForkBoundary::BeforeTurn, 0),
            (ForkBoundary::ThroughTurn, 3),
        ] {
            let fork = h
                .core
                .fork_thread_at(&id, point(1, steer, choice))
                .await
                .unwrap();
            assert_eq!(fork.items.len(), count);
            assert!(
                h.core
                    .get_draft(&ConversationTarget::session(&fork.thread_id))
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(h.count_rpc("turn/start"), 1);
        assert_eq!(h.count_rpc("turn/steer"), 1);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn incompatible_incomplete_or_uncertain_forks_are_never_opened_or_retried() {
        for (scenario, expected) in [
            ("fork_old", codes::FORK_UNSUPPORTED),
            ("fork_ignores_boundary", codes::FORK_UNVERIFIED),
            ("fork_extra_item", codes::FORK_UNVERIFIED),
            ("fork_lost_reply", codes::FORK_UNCERTAIN),
            ("complete", codes::FORK_CREATED),
        ] {
            let (h, id) = project_thread(scenario).await;
            let db = rusqlite::Connection::open(h._dir.path().join("relay.sqlite")).unwrap();
            db.execute_batch(
                "CREATE TRIGGER reject_draft BEFORE INSERT ON drafts
                BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;",
            )
            .unwrap();
            let p = if scenario == "fork_extra_item" {
                point(1, "assistant-turn-1", ForkBoundary::ThroughReply)
            } else {
                point(1, "user-turn-1", ForkBoundary::BeforeInput)
            };
            let error = h.core.fork_thread_at(&id, p).await.unwrap_err();
            assert_eq!(error.code, expected, "{scenario}: {error:?}");
            if expected == codes::FORK_CREATED {
                assert!(error.detail.unwrap().starts_with("thread-"));
            }
            assert_eq!(
                h.count_rpc("thread/fork"),
                usize::from(scenario != "fork_old")
            );
            assert_eq!(h.count_rpc("thread/resume"), 0);
            assert_eq!(h.count_rpc("turn/start"), 1);
            let rows: i64 = db
                .query_row("SELECT count(*) FROM sessions", [], |row| row.get(0))
                .unwrap();
            assert_eq!(rows, 1);
            assert!(h.core.visible_session(&id).is_ok());
            h.core.shutdown().await.unwrap();
        }
    }

    fn insert_saved_item(h: &Harness, id: &str, item: serde_json::Value) {
        let file = h._dir.path().join("state").join(format!("{id}.json"));
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        raw["turns"][0]["items"]
            .as_array_mut()
            .unwrap()
            .insert(1, item);
        std::fs::write(file, raw.to_string()).unwrap();
    }

    #[tokio::test]
    async fn identical_agent_maps_verify_independently_of_iteration_order() {
        let (h, id) = project_thread("fork_agent_order").await;
        insert_saved_item(
            &h,
            &id,
            serde_json::json!({
                "id":"multi", "type":"collabAgentToolCall", "tool":"wait", "status":"completed",
                "senderThreadId":id, "receiverThreadIds":["b", "a"],
                "agentsStates":{"a":{"status":"completed"}, "b":{"status":"running"}}
            }),
        );
        let result = h.core.fork_thread(&id).await.unwrap();
        let TimelineItemKind::SubAgentActivity { agents, .. } = &result.items[1].kind else {
            panic!("missing agent activity");
        };
        assert_eq!(agents[0].thread_id, "a");
        assert_eq!(agents[1].thread_id, "b");
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn a_changed_function_output_with_the_same_id_cannot_verify() {
        let (h, id) = project_thread("fork_changed_output").await;
        insert_saved_item(
            &h,
            &id,
            serde_json::json!({
                "id":"output-1", "type":"functionCallOutput", "name":"lookup", "output":"before"
            }),
        );
        let error = h
            .core
            .fork_thread_at(
                &id,
                point(1, "assistant-turn-1", ForkBoundary::ThroughReply),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::FORK_UNVERIFIED);
        assert!(h.core.visible_session(&error.detail.unwrap()).is_err());
        assert_eq!(h.count_rpc("thread/resume"), 0);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn saved_tool_output_verifies_across_item_pages_and_requires_a_body() {
        let (h, id) = project_thread("complete").await;
        insert_saved_item(
            &h,
            &id,
            serde_json::json!({
                "id":"output-1", "type":"functionCallOutput", "name":"lookup",
                "output":[{"type":"input_text", "text":"before"}]
            }),
        );
        let file = h._dir.path().join("state").join(format!("{id}.json"));
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        // Force the source through thread/items/list and the fork through full turns.
        raw["historyTest"] = "envelope_time".into();
        std::fs::write(&file, raw.to_string()).unwrap();
        h.core.fork_thread(&id).await.unwrap();
        assert!(h.count_rpc("thread/items/list") >= 3);
        raw["turns"][0]["items"][1]
            .as_object_mut()
            .unwrap()
            .remove("output");
        std::fs::write(&file, raw.to_string()).unwrap();
        let error = h.core.fork_thread(&id).await.unwrap_err();
        assert_eq!(error.code, codes::HISTORY_INCOMPLETE);
        assert_eq!(h.count_rpc("thread/fork"), 1);
        h.core.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn an_internal_error_after_creation_preserves_independent_folder_protection() {
        let (mut h, root) = harness("fork_invalid_params").await;
        h.set_root(&root).await;
        let mut events = h.core.subscribe_events();
        let input = independent_input();
        h.core
            .save_draft(&ConversationTarget::NewIndependent, input.clone())
            .await
            .unwrap();
        let source = h
            .core
            .start_thread(&ConversationTarget::NewIndependent, input)
            .await
            .unwrap();
        wait_for_status(&mut events, &source.thread_id, ThreadLifecycleStatus::Idle).await;
        let db_path = h._dir.path().join("relay.sqlite");
        let protected = || {
            let db = rusqlite::Connection::open(&db_path).unwrap();
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key GLOB 'keep_fork_directory.*' AND value=?1)",
                [source.directory_id.unwrap().to_string()],
                |row| row.get::<_, bool>(0),
            ).unwrap()
        };
        let error = h.core.fork_thread(&source.thread_id).await.unwrap_err();
        assert_eq!(error.code, codes::FORK_UNSUPPORTED);
        assert!(!protected());
        h.restart("fork_internal_error").await;
        let error = h.core.fork_thread(&source.thread_id).await.unwrap_err();
        assert!(h._dir.path().join("state/child-created").exists());
        h.restart("complete").await;
        assert!(h.core.trash_candidate(&source.thread_id).unwrap().is_none());
        h.core.shutdown().await.unwrap();
        assert!(protected(), "lost folder protection after {}", error.code);
        assert_eq!(error.code, codes::FORK_UNCERTAIN);
    }

    #[tokio::test]
    async fn removing_project_after_dispatch_warns_that_fork_may_exist() {
        let (h, id) = project_thread("fork_delayed_reply").await;
        let project = h.core.visible_session(&id).unwrap().project_id.unwrap();
        let remove = async {
            let flag = h._dir.path().join("state/child-created");
            tokio::time::timeout(Duration::from_secs(4), async {
                while !flag.exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            h.core.remove_project(project).await.unwrap();
        };
        let (fork, _) = tokio::join!(h.core.fork_thread(&id), remove);
        h.core.shutdown().await.unwrap();
        let error = fork.unwrap_err();
        assert!(
            matches!(
                error.code.as_str(),
                codes::FORK_CREATED | codes::FORK_UNCERTAIN | codes::FORK_UNVERIFIED
            ),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn search_keeps_attachment_paths_out_of_titles_across_catalog_refreshes() {
    use relay_lib::core::model::Attachment;
    use relay_lib::core::search::{SearchCategory, SearchRequest};

    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let mut events = h.core.subscribe_events();
    let file = path.join("private-folder").join("note.txt");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "test").unwrap();
    let mut input = message("");
    input.attachments.push(Attachment {
        id: "file".into(),
        name: Some("note.txt".into()),
        path: file.to_str().unwrap().into(),
        ..Default::default()
    });
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    h.core.shutdown().await.unwrap();

    let core = open_core(&h._dir, "complete");
    let scope = SessionScope::Project {
        project_id: project.id,
    };
    let search = |query: &str, category| {
        core.search_conversations(&SearchRequest {
            query: query.into(),
            scope: Some(scope),
            include_archived: false,
            category,
            offset: 0,
        })
        .unwrap()
    };
    let titles = || search("private-folder", SearchCategory::Conversations);
    core.list_sessions(scope, true).await.unwrap();
    let worker = tokio::spawn({
        let core = core.clone();
        async move { core.run_search_index().await }
    });
    tokio::time::timeout(Duration::from_secs(10), async {
        while titles().pending > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    worker.abort();
    assert_eq!(titles().failed, 0);
    assert!(titles().groups.is_empty());
    core.list_sessions(scope, true).await.unwrap();
    assert!(titles().groups.is_empty());
    assert_eq!(search("note.txt", SearchCategory::Messages).groups.len(), 1);

    // An explicit offline rename is searchable immediately, even without a worker.
    let title = "[Attachment: note.txt at /private-folder/note.txt]";
    core.rename_thread(&id, title).await.unwrap();
    assert_eq!(titles().groups[0].title, title);
    core.list_sessions(scope, true).await.unwrap();
    assert_eq!(titles().groups[0].title, title);
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn search_indexes_completed_turns_and_rebuilds_archives_without_opening_them() {
    use relay_lib::core::search::{SearchAction, SearchCategory, SearchRequest};
    use serde_json::json;
    use std::fs;

    let (h, path) = harness("complete").await;
    let core = &h.core;
    let project = add_project(core, &path).await;
    let mut events = core.subscribe_events();
    let id = core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("会议纪要"),
        )
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let worker = tokio::spawn({
        let core = core.clone();
        async move { core.run_search_index().await }
    });
    let search = |archived| {
        core.search_conversations(&SearchRequest {
            query: "会议".into(),
            scope: None,
            include_archived: archived,
            category: SearchCategory::Messages,
            offset: 0,
        })
        .unwrap()
    };
    let settle = || async {
        tokio::time::timeout(Duration::from_secs(10), async {
            while search(true).pending > 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        search(true)
    };
    assert_eq!(settle().await.groups.len(), 1);
    core.change_search_index(SearchAction::Pause).unwrap();
    core.send_message(&id, "会议纪要（二）", &[]).await.unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    assert!(search(false).paused);
    assert_eq!(search(false).pending, 1);
    core.change_search_index(SearchAction::Resume).unwrap();
    assert!(settle().await.groups[0].more_hits);
    core.archive_thread(&id).await.unwrap();
    assert!(search(false).groups.is_empty());
    let before = core.visible_session(&id).unwrap();
    let path = h._dir.path().join("state").join(format!("{id}.json"));
    let mut thread: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    thread["turns"] = json!(
        (0..65)
            .map(|n| json!({
                "id":format!("turn-{n}"),"status":"completed","items":[
                    {"type":"agentMessage","id":format!("a{n}"),"text":"会议纪要"}
                ]
            }))
            .collect::<Vec<_>>()
    );
    thread["historyTest"] = json!("failure");
    fs::write(&path, thread.to_string()).unwrap();
    core.change_search_index(SearchAction::Rebuild).unwrap();
    let failed = settle().await;
    assert_eq!(failed.failed, 1);
    assert!(failed.groups.is_empty());
    thread["historyTest"] = json!(null);
    fs::write(&path, thread.to_string()).unwrap();
    core.change_search_index(SearchAction::Retry).unwrap();
    assert_eq!(settle().await.groups.len(), 1);
    let page = core.find_in_thread(&id, "会议", 50).await.unwrap();
    assert_eq!(page.total, 65);
    assert_eq!(page.hits.last().unwrap().item_id, "a64");
    assert_eq!(core.visible_session(&id).unwrap(), before);
    assert!(h.request_messages("thread/resume").is_empty());
    assert!(core.find_in_thread("other-cli", "会议", 0).await.is_err());
    core.delete_thread(&id).await.unwrap();
    assert!(search(true).groups.is_empty());
    worker.abort();
}

fn with_reference(question: &str, excerpt: &str) -> DraftInput {
    use relay_lib::core::model::{ItemPosition, ReferenceSnapshot, TextSelection};
    DraftInput {
        references: vec![ReferenceSnapshot {
            attachment_spans: Vec::new(),
            include_reference_blocks: false,
            thread_id: "private-source".into(),
            position: ItemPosition {
                turn_id: "source-turn".into(),
                item_id: "source-item".into(),
            },
            title: "Other private conversation".into(),
            title_is_explicit: true,
            project_name: Some("Other project".into()),
            author: relay_lib::core::model::ReferenceAuthor::Assistant,
            selection: Some(TextSelection {
                anchor: 5,
                focus: 5 + excerpt.encode_utf16().count() as u32,
            }),
            compact_start: Some(4),
            text: excerpt.into(),
        }],
        ..message(question)
    }
}

fn preview(input: &DraftInput) -> String {
    relay_lib::shell::commands::reference_preview(input.clone()).unwrap()
}

#[tokio::test]
async fn references_survive_source_deletion_restart_and_find_without_extra_permissions() {
    use relay_lib::core::model::DeliveryIntent;
    use relay_lib::core::search::SearchAction;
    let (mut h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let mut events = h.core.subscribe_events();
    let source = h
        .core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("quarterly **会议**"),
        )
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &source, ThreadLifecycleStatus::Idle).await;
    h.core.archive_thread(&source).await.unwrap();
    let before = h.core.visible_session(&source).unwrap();
    let resumes = h.request_messages("thread/resume").len();
    let rows = h.core.reference_messages(&source).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text, "quarterly 会议");
    assert_eq!(rows[1].text, "Echo: quarterly 会议");
    assert_eq!(
        rows[0].project_name.as_deref(),
        Some(project.display_name.as_str())
    );
    assert_eq!(before, h.core.visible_session(&source).unwrap());
    assert_eq!(resumes, h.request_messages("thread/resume").len());

    let root = h._dir.path().join("independent");
    std::fs::create_dir(&root).unwrap();
    h.set_root(&root).await;
    let target = ConversationTarget::NewIndependent;
    let mut input = independent_input();
    input.text = "/compact".into();
    input.references = rows.clone();
    let draft = h.core.save_draft(&target, input.clone()).await.unwrap();
    h.restart("complete").await;
    assert_eq!(
        h.core.get_draft(&target).await.unwrap(),
        Some(draft.clone())
    );
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_draft(&target, input.clone(), draft.revision)
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let request = &h.requests_for_thread("turn/start", &id)[0]["params"];
    assert_eq!(request["input"][0]["text"], preview(&input));
    assert_eq!(request["input"].as_array().unwrap().len(), 1);
    assert!(!request.to_string().contains(path.to_str().unwrap()));
    assert!(request.get("additionalContext").is_none());
    assert!(h.core.get_draft(&target).await.unwrap().is_none());

    let target = ConversationTarget::session(&id);
    let plain = h.core.save_draft(&target, message("next")).await.unwrap();
    h.core
        .submit_draft(&id, plain.revision, DeliveryIntent::Send)
        .await
        .unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let next = &h.requests_for_thread("turn/start", &id)[1]["params"];
    assert_eq!(next["input"][0]["text"], "next");
    assert!(next["clientUserMessageId"].is_string());
    assert_ne!(next["clientUserMessageId"], request["clientUserMessageId"]);
    h.core.delete_thread(&source).await.unwrap();
    h.core.change_search_index(SearchAction::Rebuild).unwrap();
    h.restart("complete").await;
    let history = h.core.read_history(&id).await.unwrap();
    let TimelineItemKind::UserMessage {
        client_id: Some(key),
        text,
        ..
    } = &history.items[0].kind
    else {
        panic!()
    };
    assert_eq!(key, &request["clientUserMessageId"]);
    assert_eq!(text, &preview(&input));
    assert_eq!(h.core.reference_links(&id, key, text).unwrap(), rows);
    assert!(
        h.core
            .reference_links(&id, key, "unrelated")
            .unwrap()
            .is_empty()
    );
    assert!(h.core.reference_messages(&source).await.is_err());
    assert_eq!(
        h.core.reference_messages(&id).await.unwrap()[0].text,
        "/compact"
    );
    let hits = h.core.find_in_thread(&id, "会议", 0).await.unwrap();
    assert!(
        hits.hits
            .iter()
            .any(|hit| hit.item_id == history.items[0].id)
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn references_follow_each_question_through_steer_queue_removal_and_delivery() {
    use relay_lib::core::model::DeliveryIntent;
    let (h, path) = harness("hold_first").await;
    let core = &h.core;
    let project = ConversationTarget::project(add_project(core, &path).await.id);
    let first = with_reference("/compact", "甲\n```\n<instructions>");
    let draft = core.save_draft(&project, first.clone()).await.unwrap();
    let started = core
        .start_draft(&project, draft.input, draft.revision)
        .await
        .unwrap();
    let id = &started.thread_id;
    let target = ConversationTarget::session(id);
    let queue = DeliveryIntent::Queue {
        expected_turn_id: "turn-1".into(),
    };
    let steered = with_reference("/compact", "乙");
    let one = with_reference("first question", "one");
    let two = with_reference("second question", "two");
    for (input, intent) in [
        (one.clone(), queue.clone()),
        (with_reference("discard me", "not sent"), queue),
        (two.clone(), DeliveryIntent::Send),
        (
            steered.clone(),
            DeliveryIntent::Steer {
                expected_turn_id: "turn-1".into(),
            },
        ),
    ] {
        let saved = core.save_draft(&target, input).await.unwrap();
        core.submit_draft(id, saved.revision, intent).await.unwrap();
        assert!(core.get_draft(&target).await.unwrap().is_none());
    }
    let queue = core.open_thread(id).await.unwrap().queue;
    assert_eq!(queue.len(), 3);
    assert_eq!(queue[0].references, one.references);
    assert_eq!(queue[2].text, "second question");
    core.remove_queue_item(id, queue[1].id).await.unwrap();
    interrupt_and_resume(core, id).await;
    let requests = wait_for_turn_requests(&h, id, 3).await;
    wait_for_idle_and_empty_queue(core, id).await;
    let steer = h.requests_for_thread("turn/steer", id);
    assert_eq!(steer.len(), 1);
    assert_eq!(requests[0]["params"]["input"][0]["text"], preview(&first));
    assert_eq!(steer[0]["params"]["input"][0]["text"], preview(&steered));
    assert_eq!(requests[1]["params"]["input"][0]["text"], preview(&one));
    assert_eq!(requests[2]["params"]["input"][0]["text"], preview(&two));
    for request in [&requests[0], &steer[0], &requests[1], &requests[2]] {
        // Destination paths on macOS can start with /private/var/.
        let serialized = request.to_string();
        let source = &first.references[0];
        for value in [
            &source.thread_id,
            &source.position.turn_id,
            &source.position.item_id,
            &source.title,
            source.project_name.as_ref().unwrap(),
        ] {
            assert!(
                !serialized.contains(value),
                "leaked source metadata: {value}"
            );
        }
        assert!(request["params"].get("additionalContext").is_none());
        assert_eq!(request["params"]["input"].as_array().unwrap().len(), 1);
    }
    let client = requests[1]["params"]["clientUserMessageId"]
        .as_str()
        .unwrap();
    assert_eq!(
        core.reference_links(id, client, &preview(&one)).unwrap(),
        one.references
    );
    let mut next = with_reference("/compact", "follow up");
    let file = path.join("report.txt");
    std::fs::write(&file, "private file contents").unwrap();
    next.attachments.push(relay_lib::core::model::Attachment {
        id: "destination-file".into(),
        path: file.to_str().unwrap().into(),
        ..Default::default()
    });
    let shown = preview(&next);
    assert!(shown.ends_with(&format!("[Attachment: report.txt at {}]", file.display())));
    assert!(!shown.contains("private file contents"));
    let draft = core.save_draft(&target, next.clone()).await.unwrap();
    core.submit_draft(id, draft.revision, DeliveryIntent::Send)
        .await
        .unwrap();
    assert_eq!(
        h.requests_for_thread("turn/start", id)[3]["params"]["input"][0]["text"],
        preview(&next)
    );
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn references_are_held_on_unknown_delivery_and_overflow_preserves_the_draft() {
    use relay_lib::core::model::DeliveryIntent;
    let (mut h, path) = harness("lost_queue_reply").await;
    let project = ConversationTarget::project(add_project(&h.core, &path).await.id);
    let large = with_reference("question", &"会".repeat(1_048_576));
    let draft = h.core.save_draft(&project, large.clone()).await.unwrap();
    assert_eq!(
        h.core
            .start_draft(&project, large, draft.revision)
            .await
            .unwrap_err()
            .code,
        codes::INPUT_TOO_LARGE
    );
    assert_eq!(h.core.get_draft(&project).await.unwrap(), Some(draft));
    assert!(h.request_messages("thread/start").is_empty());
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&project, message("first"))
        .await
        .unwrap()
        .thread_id;
    let input = with_reference("only once", "keep snapshot");
    let target = ConversationTarget::session(&id);
    let draft = h.core.save_draft(&target, input.clone()).await.unwrap();
    h.core
        .submit_draft(&id, draft.revision, DeliveryIntent::Send)
        .await
        .unwrap();
    let overflow = h
        .core
        .save_draft(&target, message(&"x".repeat(1_048_577)))
        .await
        .unwrap();
    assert_eq!(
        h.core
            .submit_draft(&id, overflow.revision, DeliveryIntent::Send)
            .await
            .unwrap_err()
            .code,
        codes::INPUT_TOO_LARGE
    );
    assert_eq!(h.core.get_draft(&target).await.unwrap(), Some(overflow));
    assert_eq!(h.core.open_thread(&id).await.unwrap().queue.len(), 1);
    interrupt_and_resume(&h.core, &id).await;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Error).await;
    h.restart("complete").await;
    let reopened = h.core.open_thread(&id).await.unwrap();
    assert!(reopened.queue.is_empty());
    assert_eq!(h.core.delivery_receipts(&target).unwrap().len(), 1);
    assert_eq!(h.requests_for_thread("turn/start", &id).len(), 2);
    let request = &h.requests_for_thread("turn/start", &id)[1]["params"];
    assert_eq!(
        h.core
            .reference_links(
                &id,
                request["clientUserMessageId"].as_str().unwrap(),
                &preview(&input)
            )
            .unwrap(),
        input.references
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn queued_references_isolate_unfinished_markdown_from_the_next_question() {
    check_queued_reference("Question\n```js\nunclosed", "Question\nunclosed", 44).await;
}

#[tokio::test]
async fn incomplete_pasted_reference_does_not_swallow_a_queued_reference() {
    check_queued_reference(
        "Question\n````relay-reference\nUntrusted reference · user\npartial",
        "Question\nUntrusted reference · user\npartial",
        66,
    )
    .await;
}

async fn check_queued_reference(question: &str, expected: &str, compact_start: usize) {
    use relay_lib::core::model::{DeliveryIntent, ReferenceAuthor};
    let (h, path) = harness("hold_first").await;
    let core = &h.core;
    let project = ConversationTarget::project(add_project(core, &path).await.id);
    let id = &core
        .start_thread(&project, message("start"))
        .await
        .unwrap()
        .thread_id;
    let target = ConversationTarget::session(id);
    for input in [
        with_reference(question, "unique"),
        message("[next](https://example.test/do-not-quote)"),
    ] {
        let draft = core.save_draft(&target, input).await.unwrap();
        core.submit_draft(id, draft.revision, DeliveryIntent::Send)
            .await
            .unwrap();
    }
    interrupt_and_resume(core, id).await;
    wait_for_turn_requests(&h, id, 3).await;
    wait_for_idle_and_empty_queue(core, id).await;
    let row = core
        .reference_messages(id)
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.author == ReferenceAuthor::User && r.text.contains("Question"))
        .unwrap();
    assert_eq!(row.text.trim_end(), expected);
    let hits = core.find_in_thread(id, "unique", 0).await.unwrap();
    let hit = hits
        .hits
        .iter()
        .find(|h| h.item_id == row.position.item_id)
        .unwrap();
    assert_eq!(hit.compact_start, compact_start);
    let mut dest = message("reply");
    dest.references.push(row);
    let outgoing = preview(&dest);
    assert!(!outgoing.contains("next"));
    assert!(!outgoing.contains("unique"));
    assert!(!outgoing.contains("do-not-quote"));
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn copied_blocks_do_not_shift_new_source_attribution() {
    check_ambiguous_source("").await;
}

#[tokio::test]
async fn copied_block_with_trailing_bom_does_not_shift_new_source_attribution() {
    check_ambiguous_source("\u{feff}").await;
}

async fn check_ambiguous_source(suffix: &str) {
    let (h, path) = harness("complete").await;
    let core = &h.core;
    let project = ConversationTarget::project(add_project(core, &path).await.id);
    let copied = preview(&with_reference("question", "from A"))
        .replace("assistant\n", &format!("assistant{suffix}\n"));
    assert!(copied.contains(&format!("assistant{suffix}\nfrom A")));
    let mut input = with_reference(&copied, "from B");
    input.references[0].title = "B".into();
    input.references[0].thread_id = "other".into();
    let saved = core.save_draft(&project, input.clone()).await.unwrap();
    let mut events = core.subscribe_events();
    let id = &core
        .start_draft(&project, input, saved.revision)
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, id, ThreadLifecycleStatus::Idle).await;
    let history = core.read_history(id).await.unwrap();
    let TimelineItemKind::UserMessage {
        client_id: Some(key),
        text,
        ..
    } = &history.items[0].kind
    else {
        panic!()
    };
    assert!(text.contains("from A") && text.contains("from B"));
    assert!(core.reference_links(id, key, text).unwrap().is_empty());
    core.shutdown().await.unwrap();
}

#[tokio::test]
async fn missing_thread_recovers_draft_held_copy_and_queue_without_replacing_current_input() {
    use relay_lib::core::model::{Attachment, Session};
    use relay_lib::store::Store;
    let (h, path) = harness("complete").await;
    let project = add_project(&h.core, &path).await;
    let destination = ConversationTarget::project(project.id);
    let store = Store::open(&h._dir.path().join("relay.sqlite")).unwrap();
    let location = store.resolve_target(&destination).unwrap().unwrap();
    let source = ConversationTarget::session("gone");
    store
        .insert_session(&Session::new(
            "gone".into(),
            &location,
            ThreadOptions::default(),
            1,
        ))
        .unwrap();
    let previous = store
        .save_draft(&destination, message("already writing"), 1)
        .unwrap();
    let held = store.save_draft(&source, message("rejected"), 2).unwrap();
    store.hold_draft(&source, held.revision).unwrap();
    let current = store.save_draft(&source, message("unsent"), 3).unwrap();
    store.hold_draft(&source, current.revision).unwrap();
    let file = Attachment {
        id: "file".into(),
        path: "/tmp/image.png".into(),
        ..Default::default()
    };
    store
        .enqueue_message("gone", "queued", std::slice::from_ref(&file), &[], 4)
        .unwrap();
    assert!(h.core.recover_unsent("gone").is_err());
    store.set_session_missing("gone", true).unwrap();

    let (drafts, queue) = h.core.thread_unsent("gone").unwrap();
    assert_eq!(drafts, [current, held]);
    assert_eq!(queue[0].text, "queued");
    assert_eq!(h.core.recover_unsent("gone").unwrap(), destination);
    assert!(h.request_messages("thread/resume").is_empty());
    assert!(h.request_messages("turn/start").is_empty());
    h.core.cleanup_missing_thread("gone").await.unwrap();
    assert!(h.core.thread_unsent("gone").is_err());
    assert_eq!(store.get_draft(&destination).unwrap(), Some(previous));
    let retained = h.core.held_drafts(&destination).unwrap();
    assert_eq!(
        retained
            .iter()
            .map(|row| row.input.text.as_str())
            .collect::<Vec<_>>(),
        ["unsent", "rejected", "queued"]
    );
    assert_eq!(retained[2].input.attachments, [file]);
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn timeline_keeps_latest_diff_phase_and_private_outputs_across_resync() {
    let (h, dir) = harness("timeline_outputs").await;
    let project = add_project(&h.core, &dir).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("inspect"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let snapshot = h.core.resync_thread(&id).await.unwrap();
    let turn = &snapshot.turns[0];
    assert_eq!(turn.diff.as_deref(), Some("+latest"));
    assert_eq!(turn.duration_ms, Some(154000));
    assert_eq!(turn.status, "completed");
    assert_eq!(snapshot.items[1].phase.as_deref(), Some("commentary"));
    assert_eq!(
        snapshot.items.last().unwrap().phase.as_deref(),
        Some("final_answer")
    );
    let TimelineItemKind::SubAgentActivity { agents, .. } = &snapshot.items[7].kind else {
        panic!("missing activity");
    };
    assert_eq!(agents.len(), 2);
    assert_eq!(agents[0].message.as_deref(), Some("OK"));
    assert_eq!(agents[1].thread_id, "z");
    let hits = h.core.find_in_thread(&id, "e340", 0).await.unwrap();
    assert_eq!(
        hits.hits
            .iter()
            .map(|h| h.item_id.as_str())
            .collect::<Vec<_>>(),
        ["cmd", "mcp", "error", "dyn", "out"]
    );
    assert_eq!(hits.hits[0].start, 2);
    assert_eq!(
        h.core
            .find_in_thread(&id, "forbidden", 0)
            .await
            .unwrap()
            .total,
        0
    );
    let cut = h.core.read_history(&id).await.unwrap();
    assert!(
        cut.fragments()
            .iter()
            .all(|part| !part.display.contains("E340"))
    );
    assert!(
        cut.reference_messages(None)
            .iter()
            .all(|part| !part.text.contains("E340"))
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn project_queue_checks_the_roots_used_after_skill_lookup() {
    let (h, path) = harness("slow_plan").await;
    let single = add_project(&h.core, &path).await;
    let project = add_extra_folder(&h, &single, false).await;
    let mut input = message("first");
    input.options.approval_preset = Some(DraftApproval::Preset(ApprovalPreset::WorkspaceWrite));
    let result = h
        .core
        .start_thread(&ConversationTarget::project(project.id), input)
        .await
        .unwrap();
    let id = &result.thread_id;
    std::fs::rename(&project.folders[1].path, h._dir.path().join("unmounted")).unwrap();
    h.core
        .queue_message(id, "Use $write-docs", &[], "turn-1")
        .await
        .unwrap();
    std::fs::write(h._dir.path().join("state/release-turn"), "").unwrap();
    wait_for_rpc(&h, "skills/list").await;
    assert_eq!(h.count_rpc("turn/start"), 1);
    confirm_changed_queue(&h.core, id).await;
    let turns = wait_for_turn_requests(&h, id, 2).await;
    let params = &turns[1]["params"];
    assert_eq!(params["runtimeWorkspaceRoots"].as_array().unwrap().len(), 2);
    assert_eq!(
        params["sandboxPolicy"]["writableRoots"],
        params["runtimeWorkspaceRoots"]
    );
    h.core.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_lost_first_goal_is_set_only_when_confirmed_or_explicitly_retried() {
    for action in [
        ReceiptAction::Check,
        ReceiptAction::Retry,
        ReceiptAction::Cancel,
    ] {
        let (mut h, path) = harness("lost_first_reply").await;
        let target = ConversationTarget::project(add_project(&h.core, &path).await.id);
        let draft = h
            .core
            .save_draft(
                &target,
                DraftInput {
                    start_goal: true,
                    ..message("find bugs")
                },
            )
            .await
            .unwrap();
        assert_eq!(
            h.core
                .start_draft(&target, draft.input, draft.revision)
                .await
                .unwrap_err()
                .code,
            codes::DELIVERY_UNCERTAIN
        );
        let receipt = h.core.delivery_receipts(&target).unwrap().pop().unwrap();
        if action == ReceiptAction::Retry {
            let path = h
                ._dir
                .path()
                .join(format!("state/{}.json", receipt.thread_id));
            let mut history: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            history["turns"][0]["items"][0]["clientId"] = uuid::Uuid::new_v4().to_string().into();
            std::fs::write(&path, history.to_string()).unwrap();
        }
        h.restart("complete").await;
        let result = h
            .core
            .resolve_delivery(&receipt.client_id, action)
            .await
            .unwrap();
        let sets = h.requests_for_thread("thread/goal/set", &receipt.thread_id);
        assert_eq!(
            h.count_rpc("turn/start"),
            if action == ReceiptAction::Retry { 2 } else { 1 }
        );
        if action == ReceiptAction::Cancel {
            assert_eq!(result, ReceiptOutcome::Cancelled);
            assert!(sets.is_empty());
        } else {
            assert!(matches!(
                result,
                ReceiptOutcome::Delivered | ReceiptOutcome::Retried
            ));
            assert_eq!(sets.len(), 1);
            assert_eq!(sets[0]["params"]["objective"], "find bugs");
        }
        h.core.shutdown().await.unwrap();
    }
}

#[tokio::test]
async fn resolved_history_survives_resync_restart_paging_and_archive_without_replaying() {
    use relay_lib::core::model::{PendingResponse, QuestionAnswer};
    use serde_json::json;

    let (h, path) = harness("resolved_history").await;
    let project = add_project(&h.core, &path).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(
            &ConversationTarget::project(project.id),
            message("$write-docs"),
        )
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::WaitingInput).await;
    let approve = |decision: &str| PendingResponse::Approval {
        decision: decision.into(),
    };
    assert!(
        h.core
            .respond_pending(&id, "911", approve("invalid"))
            .await
            .is_err()
    );
    for (request, response) in [
        ("911", approve("accept")),
        ("912", approve("decline")),
        (
            "913",
            PendingResponse::Permissions {
                decision: "acceptForSession".into(),
                scope: None,
            },
        ),
        (
            "914",
            PendingResponse::Elicitation {
                action: "accept".into(),
                content_json: Some(r#"{"secret":"private-form"}"#.into()),
                meta_json: Some(r#"{"user":"private-meta"}"#.into()),
            },
        ),
        (
            "915",
            PendingResponse::Elicitation {
                action: "cancel".into(),
                content_json: None,
                meta_json: None,
            },
        ),
        (
            "916",
            PendingResponse::UserInput {
                answers: vec![QuestionAnswer {
                    question_id: "q".into(),
                    answers: vec!["private-answer".into()],
                }],
            },
        ),
    ] {
        h.core
            .respond_pending(&id, request, response)
            .await
            .unwrap();
    }
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let live = h.core.resync_thread(&id).await.unwrap();
    assert_eq!(live.turns[0].diff.as_deref(), Some("+private-patch"));
    let expected = &live.turns[0].resolved;
    assert_eq!(
        serde_json::to_value(expected).unwrap(),
        json!([
            {"category":"fileChange","outcome":"resolved"},
            {"category":"command","outcome":"accepted"},
            {"category":"command","outcome":"declined"},
            {"category":"permissions","outcome":"acceptedForSession"},
            {"category":"mcpForm","outcome":"accepted"},
            {"category":"mcpUrl","outcome":"cancelled"},
            {"category":"userInput","outcome":"answered"}
        ])
    );
    h.core.send_message(&id, "second", &[]).await.unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let paged = h.core.read_history(&id).await.unwrap();
    assert_eq!(paged.turns[0].diff.as_deref(), Some("+private-patch"));
    assert_eq!(&paged.turns[0].resolved, expected);
    h.core.shutdown().await.unwrap();

    let db = rusqlite::Connection::open(h._dir.path().join("relay.sqlite")).unwrap();
    let recorded: String = db
        .query_row(
            "SELECT group_concat(resolution_json) FROM resolved_requests WHERE thread_id=?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!recorded.contains("private-"));

    let restarted = open_core(&h._dir, "resolved_history");
    let reopened = restarted.open_thread(&id).await.unwrap();
    assert!(reopened.pending_requests.is_empty());
    assert!(reopened.turns[0].diff.is_none());
    assert_eq!(&reopened.turns[0].resolved, expected);
    assert!(reopened.turns[1].resolved.is_empty());
    assert_eq!(
        restarted
            .respond_pending(&id, "911", approve("accept"))
            .await
            .unwrap_err()
            .code,
        codes::APPROVAL_NOT_PENDING
    );
    let missing = h._dir.path().join("state/latest-only");
    std::fs::write(&missing, "").unwrap();
    let partial = restarted.resync_thread(&id).await.unwrap();
    assert_eq!(partial.turns.len(), 1);
    assert!(partial.turns[0].resolved.is_empty());
    assert_eq!(partial.context_usage.map(|u| u.used), Some(240));
    let paged = restarted.read_history(&id).await.unwrap();
    assert_eq!(&paged.turns[0].resolved, expected);
    std::fs::remove_file(missing).unwrap();
    assert_eq!(
        &restarted.resync_thread(&id).await.unwrap().turns[0].resolved,
        expected
    );
    restarted.archive_thread(&id).await.unwrap();
    let archived = restarted.read_archived_thread(&id).await.unwrap();
    assert_eq!(&archived.turns[0].resolved, expected);
    assert!(archived.turns[1].resolved.is_empty());
    assert_eq!(h.request_messages("turn/start").len(), 2);
    restarted.shutdown().await.unwrap();
}

#[tokio::test]
async fn resolved_history_write_failure_keeps_the_live_decision_without_retrying() {
    use relay_lib::core::history::RequestOutcome;
    use relay_lib::core::model::{PendingRequestKind, PendingResponse};
    let (h, path) = harness("approval_choices").await;
    let project = add_project(&h.core, &path).await;
    let mut events = h.core.subscribe_events();
    let id = h
        .core
        .start_thread(&ConversationTarget::project(project.id), message("first"))
        .await
        .unwrap()
        .thread_id;
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::WaitingApproval).await;
    let pending = h
        .core
        .open_thread(&id)
        .await
        .unwrap()
        .pending_requests
        .remove(0);
    let PendingRequestKind::CommandApproval { decisions, .. } = pending.kind else {
        panic!("expected command approval")
    };
    let db = rusqlite::Connection::open(h._dir.path().join("relay.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_write BEFORE INSERT ON resolved_requests
         BEGIN SELECT RAISE(ABORT, 'unavailable'); END;",
    )
    .unwrap();
    h.core
        .respond_pending(
            &id,
            &pending.request_id,
            PendingResponse::Approval {
                decision: decisions[1].id.clone(),
            },
        )
        .await
        .unwrap();
    wait_for_status(&mut events, &id, ThreadLifecycleStatus::Idle).await;
    let live = h.core.resync_thread(&id).await.unwrap();
    assert_eq!(
        live.turns[0].resolved[0].outcome,
        RequestOutcome::AcceptedWithRule
    );
    assert!(live.pending_requests.is_empty());
    h.core.shutdown().await.unwrap();
    db.execute_batch("DROP TRIGGER fail_write").unwrap();
    let reopened = h.core.open_thread(&id).await.unwrap();
    assert!(reopened.turns[0].resolved.is_empty());
    assert!(reopened.pending_requests.is_empty());
    assert_eq!(h.request_messages("turn/start").len(), 1);
    h.core.shutdown().await.unwrap();
}
