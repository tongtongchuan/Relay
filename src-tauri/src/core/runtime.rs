mod delivery;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex as SyncMutex;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::codex::engine::{HISTORY_TIMEOUT, goal_set_params};
use crate::codex::mapping::{self, IncomingServerRequest, MappedThreadEvent, ReasoningPart};
use crate::codex::presets;
use crate::codex::protocol::{
    self, RpcId, ThreadGoalClearResponse, ThreadGoalGetResponse, ThreadGoalSetResponse,
    ThreadReadResponse, ThreadResumeParams, ThreadResumeResponse, ThreadStartParams,
    ThreadStartResponse, TurnInterruptParams,
};
use crate::codex::transport::{
    RequestFailure, Transport, TransportEvent, is_missing_thread_error_message,
};
use crate::codex::{CodexCatalog, ProcessCodexEngine};
use crate::core::catalog::{CatalogService, LiveSummary};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{
    AppNotification, CoreEvent, CoreEventSink, NotificationKind, ThreadEvent,
};
use crate::core::model::{
    Attachment, PendingRequest, PendingRequestKind, PendingResponse, Project, QueuedMessage,
    SendOutcome, Session, ThreadGoal, ThreadLifecycleStatus, ThreadOptions, ThreadOptionsUpdate,
    ThreadSnapshot, TimelineItem, TimelineItemKind,
};
use crate::store::Store;

const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const GOAL_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct RuntimeService {
    inner: Arc<RuntimeInner>,
    pub(super) catalog: Arc<CatalogService>,
}

struct RuntimeInner {
    store: Arc<Store>,
    engine: Arc<ProcessCodexEngine>,
    event_sink: Arc<dyn CoreEventSink>,
    runtimes: AsyncMutex<HashMap<String, Arc<ThreadRuntime>>>,
    projects: SyncMutex<HashMap<i64, watch::Sender<()>>>,
    open_gates: SyncMutex<HashMap<String, Arc<OpenGate>>>,
    seq_counters: SyncMutex<HashMap<String, Arc<AtomicU64>>>,
    shutdown_lock: AsyncMutex<()>,
    shutdown_in_progress: AtomicBool,
    shutdown_epoch: AtomicU64,
    shutdown_cancel: watch::Sender<u64>,
}

// Dropping the project's sole sender cancels operations that have no runtime
// yet. Re-adding the same directory reuses the id but starts a new lifetime.
struct ProjectLifetime {
    project: Project,
    cancel: watch::Receiver<()>,
}

impl ProjectLifetime {
    fn check(&self) -> CoreResult<()> {
        self.cancel
            .has_changed()
            .map(|_| ())
            .map_err(|_| Self::removed())
    }

    fn removed() -> CoreError {
        CoreError::new(codes::PROJECT_NOT_FOUND, "Project was removed")
    }

    async fn run<T>(&self, work: impl Future<Output = CoreResult<T>>) -> CoreResult<T> {
        let mut cancel = self.cancel.clone();
        tokio::select! {
            biased;
            _ = cancel.changed() => Err(Self::removed()),
            result = work => result,
        }
    }
}

struct OpenGate {
    lock: AsyncMutex<()>,
    // Local edits can proceed during slow Codex I/O. Only publication must
    // be serialized with the choice between a stored and a live edit.
    edits: AsyncMutex<()>,
    generation: AtomicU64,
    cancel: watch::Sender<u64>,
}

impl OpenGate {
    fn new() -> Self {
        let (cancel, _) = watch::channel(0);
        Self {
            lock: AsyncMutex::new(()),
            edits: AsyncMutex::new(()),
            generation: AtomicU64::new(0),
            cancel,
        }
    }

    fn cancel(&self) {
        let next = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel.send_replace(next);
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }
}

async fn wait_for_generation_change(receiver: &mut watch::Receiver<u64>, generation: u64) {
    let _ = receiver.wait_for(|current| *current != generation).await;
}

fn open_cancelled_error(thread_id: &str, reason: &str) -> CoreError {
    CoreError::new(
        codes::THREAD_NOT_READY,
        format!("{reason} while opening thread {thread_id}"),
    )
}

fn shutting_down_error() -> CoreError {
    CoreError::new(codes::THREAD_NOT_READY, "Relay is shutting down")
}

struct RuntimeState {
    options: ThreadOptions,
    thread_model: Option<String>,
    thread_reasoning_effort: Option<String>,
    goal: Option<ThreadGoal>,
    title: Option<String>,
    items: Vec<TimelineItem>,
    pending: Vec<PendingRequest>,
    queue: Vec<QueuedMessage>,
    status: ThreadLifecycleStatus,
    active_turn_id: Option<String>,
    conversation_turn: Option<String>,
    last_interrupted: bool,
    last_error: Option<String>,
    plan_mode_active: bool,
    seq: u64,
}

struct PendingEntry {
    rpc_id: RpcId,
    pending: PendingRequest,
    raw_params: Value,
}

struct ThreadRuntime {
    thread_id: String,
    project_id: Option<i64>,
    project_path: String,
    parent_thread_id: Option<String>,
    read_only: bool,
    store: Arc<Store>,
    engine: Arc<ProcessCodexEngine>,
    event_sink: Arc<dyn CoreEventSink>,
    transport: Arc<Transport>,
    state: AsyncMutex<RuntimeState>,
    op: AsyncMutex<()>,
    pending_raw: SyncMutex<HashMap<String, PendingEntry>>,
    closing: AtomicBool,
    seq_counter: Arc<AtomicU64>,
}

impl RuntimeService {
    pub fn new(
        store: Arc<Store>,
        engine: Arc<ProcessCodexEngine>,
        event_sink: Arc<dyn CoreEventSink>,
    ) -> Self {
        let (shutdown_cancel, _) = watch::channel(0);
        Self {
            catalog: Arc::new(CatalogService::new(
                store.clone(),
                engine.clone(),
                event_sink.clone(),
            )),
            inner: Arc::new(RuntimeInner {
                store,
                engine,
                event_sink,
                runtimes: AsyncMutex::new(HashMap::new()),
                projects: SyncMutex::new(HashMap::new()),
                open_gates: SyncMutex::new(HashMap::new()),
                seq_counters: SyncMutex::new(HashMap::new()),
                shutdown_lock: AsyncMutex::new(()),
                shutdown_in_progress: AtomicBool::new(false),
                shutdown_epoch: AtomicU64::new(0),
                shutdown_cancel,
            }),
        }
    }

    pub fn engine(&self) -> Arc<ProcessCodexEngine> {
        Arc::clone(&self.inner.engine)
    }

    fn project_lifetime(&self, project_id: i64) -> CoreResult<ProjectLifetime> {
        let mut projects = self.inner.projects.lock();
        let project = self.inner.store.get_project(project_id)?;
        let sender = projects
            .entry(project_id)
            .or_insert_with(|| watch::channel(()).0);
        Ok(ProjectLifetime {
            project,
            cancel: sender.subscribe(),
        })
    }

    pub(super) async fn remove_project(&self, project_id: i64) -> CoreResult<()> {
        // Registration checks its lifetime under this same lock. Either we cancel
        // an unfinished open/start or we take ownership of its registered runtime.
        let removed = {
            let mut runtimes = self.inner.runtimes.lock().await;
            let mut projects = self.inner.projects.lock();
            self.catalog.projects_remove(project_id)?;
            projects.remove(&project_id);
            runtimes
                .extract_if(|_, runtime| runtime.project_id == Some(project_id))
                .map(|(_, runtime)| {
                    runtime.closing.store(true, Ordering::SeqCst);
                    runtime
                })
                .collect::<Vec<_>>()
        };
        Self::shutdown_group(removed).await;
        Ok(())
    }

    pub async fn open_thread(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        if self.inner.shutdown_in_progress.load(Ordering::SeqCst) {
            return Err(open_cancelled_error(thread_id, "Relay is shutting down"));
        }
        let gate = self.open_gate_for(thread_id);
        let generation = gate.generation.load(Ordering::SeqCst);
        let shutdown_epoch = self.inner.shutdown_epoch.load(Ordering::SeqCst);
        let mut gate_cancel = gate.cancel.subscribe();
        let mut shutdown_cancel = self.inner.shutdown_cancel.subscribe();
        // Capture the registration before waiting. A removed directory can be
        // added again with the same project id while another open holds the gate.
        let project_id = self
            .inner
            .store
            .get_session(thread_id)?
            .ok_or_else(|| CoreError::not_found("Thread", thread_id))?
            .project_id;
        let project = self.project_lifetime(project_id)?;
        let open = async {
            let _open_guard = gate.lock.lock().await;
            if self.inner.shutdown_in_progress.load(Ordering::SeqCst)
                || !gate.is_current(generation)
                || self.inner.shutdown_epoch.load(Ordering::SeqCst) != shutdown_epoch
            {
                return Err(open_cancelled_error(thread_id, "Thread open was cancelled"));
            }
            let session = self
                .inner
                .store
                .get_session(thread_id)?
                .ok_or_else(|| CoreError::not_found("Thread", thread_id))?;
            if session.is_archived() {
                return Err(CoreError::new(
                    codes::THREAD_NOT_READY,
                    "Unarchive this thread before opening it",
                ));
            }
            if let Some(runtime) = self.live_runtime(thread_id).await {
                return Ok(self.opened_snapshot(thread_id, &runtime).await);
            }

            // A catalog read can issue an archive correction. It belongs to
            // the same cancellable operation as resume and registration.
            let session = self.catalog.reconcile_archive(thread_id).await?;
            self.open_thread_inner(&session, &gate, generation, shutdown_epoch, &project)
                .await
        };
        tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut gate_cancel, generation) => {
                Err(open_cancelled_error(thread_id, "Thread open was cancelled"))
            }
            _ = wait_for_generation_change(&mut shutdown_cancel, shutdown_epoch) => {
                Err(open_cancelled_error(thread_id, "Relay is shutting down"))
            }
            result = project.run(open) => result,
        }
    }

    async fn opened_snapshot(
        &self,
        thread_id: &str,
        runtime: &Arc<ThreadRuntime>,
    ) -> ThreadSnapshot {
        let _ = self
            .inner
            .store
            .touch_session_opened(thread_id, mapping::now_ms());
        runtime.snapshot().await
    }

    async fn open_thread_inner(
        &self,
        session: &Session,
        gate: &Arc<OpenGate>,
        generation: u64,
        shutdown_epoch: u64,
        lifetime: &ProjectLifetime,
    ) -> CoreResult<ThreadSnapshot> {
        let thread_id = session.thread_id.as_str();
        let project = &lifetime.project;
        if session.is_archived() {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Unarchive this thread before opening it",
            ));
        }

        let transport = self
            .inner
            .engine
            .spawn_initialized(Some(PathBuf::from(&project.path)))
            .await?;

        let wire = presets::approval_wire(session.options.approval_preset, &project.path);
        let mut resume_params = ThreadResumeParams {
            thread_id: thread_id.to_string(),
            model: session.options.model.clone(),
            cwd: Some(project.path.clone()),
            approval_policy: Some(wire.approval_policy),
            approvals_reviewer: Some(wire.approvals_reviewer),
            sandbox: Some(wire.sandbox_mode),
            // Resume for live state only; thread/read below is the authoritative history.
            exclude_turns: Some(true),
        };

        let mut resume = match transport
            .request::<ThreadResumeResponse>(
                "thread/resume",
                serde_json::to_value(&resume_params)?,
                Some(OPEN_TIMEOUT),
            )
            .await
        {
            Ok(response) => response,
            Err(error) if is_archived_error(&error) && !session.is_archived() => {
                // Relay is authoritative for archive state. A stale Codex archive flag is
                // converged before resuming the thread.
                let converged = async {
                    transport
                        .request_value(
                            "thread/unarchive",
                            json!({ "threadId": thread_id }),
                            Some(GOAL_TIMEOUT),
                        )
                        .await?;
                    let _ = self.inner.store.set_archive_pending(thread_id, false);
                    resume_params.exclude_turns = Some(true);
                    transport
                        .request::<ThreadResumeResponse>(
                            "thread/resume",
                            serde_json::to_value(&resume_params)?,
                            Some(OPEN_TIMEOUT),
                        )
                        .await
                }
                .await;
                match converged {
                    Ok(response) => response,
                    Err(error) => {
                        let _ = transport.close().await;
                        return Err(error);
                    }
                }
            }
            Err(error) => {
                let _ = transport.close().await;
                if is_missing_error(&error) {
                    self.inner.event_sink.sessions_changed(session.project_id);
                    return Err(CoreError::new(
                        codes::SESSION_MISSING,
                        format!("Thread {thread_id} no longer exists in Codex"),
                    )
                    .with_detail(error.to_string()));
                }
                return Err(error);
            }
        };

        let mut thread = match transport
            .request::<ThreadReadResponse>(
                "thread/read",
                json!({ "threadId": thread_id, "includeTurns": true }),
                Some(HISTORY_TIMEOUT),
            )
            .await
        {
            Ok(response) => response.thread,
            Err(error) => {
                let _ = transport.close().await;
                if is_missing_error(&error) {
                    self.inner.event_sink.sessions_changed(session.project_id);
                    return Err(CoreError::new(
                        codes::SESSION_MISSING,
                        format!("Thread {thread_id} no longer exists in Codex"),
                    )
                    .with_detail(error.to_string()));
                }
                return Err(error);
            }
        };

        if thread.turns.is_empty() && !resume.thread.turns.is_empty() {
            thread.turns = std::mem::take(&mut resume.thread.turns);
        }
        if thread.name.is_none() {
            thread.name = resume.thread.name.clone();
        }
        let thread_model = thread
            .model
            .clone()
            .or(resume.model.clone())
            .or(resume.thread.model.clone());
        let thread_reasoning_effort = thread
            .reasoning_effort
            .clone()
            .or(resume.reasoning_effort.clone())
            .or(resume.thread.reasoning_effort.clone());
        let plan_mode_active = resume
            .collaboration_mode
            .as_ref()
            .map(|mode| mode.mode.eq_ignore_ascii_case("plan"))
            .unwrap_or(false);

        let goal = fetch_goal(&transport, thread_id).await;
        let _edits = gate.edits.lock().await;
        let latest = self
            .inner
            .store
            .get_session(thread_id)?
            .ok_or_else(|| CoreError::not_found("Thread", thread_id))?;
        let queue = self.inner.store.list_queue(thread_id)?;
        let runtime_state = state_from_thread(
            &thread,
            latest.options,
            thread_model,
            thread_reasoning_effort,
            goal,
            queue,
            plan_mode_active,
        );

        let runtime = Arc::new(ThreadRuntime::new(
            thread_id.to_string(),
            Some(session.project_id),
            project.path.clone(),
            None,
            false,
            Arc::clone(&self.inner.store),
            Arc::clone(&self.inner.engine),
            Arc::clone(&self.inner.event_sink),
            Arc::new(transport),
            runtime_state,
            self.seq_counter(thread_id),
        ));

        let snapshot = runtime.snapshot().await;
        {
            let mut runtimes = self.inner.runtimes.lock().await;
            lifetime.check()?;
            if self.inner.shutdown_in_progress.load(Ordering::SeqCst)
                || !gate.is_current(generation)
                || self.inner.shutdown_epoch.load(Ordering::SeqCst) != shutdown_epoch
            {
                drop(runtimes);
                let _ = runtime.transport.close().await;
                return Err(open_cancelled_error(thread_id, "Thread open was cancelled"));
            }
            runtimes.insert(thread_id.to_string(), Arc::clone(&runtime));
        }
        // Emit the initial snapshot before starting the live loop so every subsequent
        // thread event has a strictly greater seq.
        self.inner.event_sink.emit(CoreEvent::Thread {
            thread_id: thread_id.to_string(),
            seq: snapshot.seq,
            event: Box::new(ThreadEvent::Snapshot {
                snapshot: snapshot.clone(),
            }),
        });
        runtime.spawn_event_loop();
        let _ = self
            .inner
            .store
            .touch_session_opened(thread_id, mapping::now_ms());
        Ok(runtime.snapshot().await)
    }

    pub async fn start_thread(
        &self,
        project_id: i64,
        text: &str,
        attachments: &[Attachment],
    ) -> CoreResult<ThreadSnapshot> {
        validate_message(text, attachments)?;
        if self.inner.shutdown_in_progress.load(Ordering::SeqCst) {
            return Err(shutting_down_error());
        }
        let shutdown_epoch = self.inner.shutdown_epoch.load(Ordering::SeqCst);
        let mut shutdown_cancel = self.inner.shutdown_cancel.subscribe();
        if is_compact(text, attachments) {
            return Err(CoreError::invalid_request(
                "Start the thread before running /compact",
            ));
        }
        let lifetime = self.project_lifetime(project_id)?;
        let project = &lifetime.project;
        let submitted_draft = self.inner.store.get_draft(project_id)?;
        let settings = self.inner.store.get_settings()?;
        let options = ThreadOptions {
            approval_preset: settings.default_approval_preset,
            ..ThreadOptions::default()
        };

        let transport = tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut shutdown_cancel, shutdown_epoch) => {
                return Err(shutting_down_error());
            }
            result = lifetime.run(self
                .inner
                .engine
                .spawn_initialized(Some(PathBuf::from(&project.path)))) => result?,
        };
        if self.shutdown_started(shutdown_epoch) {
            let _ = transport.close().await;
            return Err(shutting_down_error());
        }
        let wire = presets::approval_wire(options.approval_preset, &project.path);
        let params = ThreadStartParams {
            model: options.model.clone(),
            cwd: Some(project.path.clone()),
            approval_policy: Some(wire.approval_policy),
            approvals_reviewer: Some(wire.approvals_reviewer),
            sandbox: Some(wire.sandbox_mode),
            ephemeral: None,
        };
        let response = match lifetime
            .run(transport.request::<ThreadStartResponse>(
                "thread/start",
                serde_json::to_value(params)?,
                Some(OPEN_TIMEOUT),
            ))
            .await
        {
            Ok(response) => response,
            Err(error) => {
                let _ = transport.close().await;
                return Err(error);
            }
        };
        let ThreadStartResponse {
            thread,
            model: response_model,
            reasoning_effort: response_reasoning_effort,
        } = response;
        if thread.id.trim().is_empty() {
            let _ = transport.close().await;
            return Err(CoreError::new(
                codes::CODEX_PROTOCOL_ERROR,
                "Codex did not return a thread id",
            ));
        }
        let thread_id = thread.id.clone();
        if self.shutdown_started(shutdown_epoch) {
            let _ = transport.close().await;
            let _ = self.inner.engine.delete_thread(&thread_id).await;
            return Err(shutting_down_error());
        }
        let now = mapping::now_ms();
        let session = Session {
            thread_id: thread_id.clone(),
            project_id,
            forked_from: thread.forked_from_id.clone(),
            created_at: now,
            archived_at: None,
            codex_archive_pending: false,
            missing: false,
            options: options.clone(),
            last_opened_at: Some(now),
        };
        let thread_model = response_model.or(thread.model.clone());
        let thread_reasoning_effort = response_reasoning_effort.or(thread.reasoning_effort.clone());
        let mut runtime_state = state_from_thread(
            &thread,
            options,
            thread_model,
            thread_reasoning_effort,
            None,
            Vec::new(),
            false,
        );
        runtime_state.status = ThreadLifecycleStatus::Starting;

        let runtime = Arc::new(ThreadRuntime::new(
            thread_id.clone(),
            Some(project_id),
            project.path.clone(),
            None,
            false,
            Arc::clone(&self.inner.store),
            Arc::clone(&self.inner.engine),
            Arc::clone(&self.inner.event_sink),
            Arc::new(transport),
            runtime_state,
            self.seq_counter(&thread_id),
        ));
        let initial_snapshot = runtime.snapshot().await;
        // The initial turn owns the runtime before other commands can see it.
        let _guard = runtime.op.lock().await;
        {
            let mut runtimes = self.inner.runtimes.lock().await;
            lifetime.check()?;
            if self.shutdown_started(shutdown_epoch) {
                drop(runtimes);
                runtime.closing.store(true, Ordering::SeqCst);
                let _ = runtime.transport.close().await;
                let _ = self.inner.engine.delete_thread(&thread_id).await;
                return Err(shutting_down_error());
            }
            self.inner.store.insert_session(&session)?;
            runtimes.insert(thread_id.clone(), Arc::clone(&runtime));
        }
        self.inner.event_sink.emit(CoreEvent::Thread {
            thread_id: thread_id.clone(),
            seq: initial_snapshot.seq,
            event: Box::new(ThreadEvent::Snapshot {
                snapshot: initial_snapshot,
            }),
        });
        runtime.spawn_event_loop();

        match runtime.start_turn_locked(text, attachments).await {
            Ok(_) => {
                if let Some(draft) = submitted_draft
                    && let Err(error) = self.inner.store.clear_submitted_draft(&draft)
                {
                    log::warn!("Failed to clear submitted draft: {error}");
                }
                self.inner.event_sink.sessions_changed(project_id);
                Ok(runtime.snapshot().await)
            }
            Err(RequestFailure::Rejected(error)) => {
                runtime.mark_error(&error).await;
                runtime.closing.store(true, Ordering::SeqCst);
                self.inner.runtimes.lock().await.remove(&thread_id);
                runtime.clear_pending_for_close().await;
                let _ = runtime.transport.close().await;
                if let Err(cleanup_error) = self.inner.store.delete_session(&thread_id) {
                    log::warn!(
                        "Could not roll back Relay session after failed first turn: {cleanup_error}"
                    );
                }
                self.inner.event_sink.sessions_changed(project_id);
                if let Err(cleanup_error) = self.inner.engine.delete_thread(&thread_id).await {
                    log::warn!(
                        "Could not delete Codex thread after failed first turn: {cleanup_error}"
                    );
                }
                Err(error)
            }
            Err(failure @ RequestFailure::Uncertain(_)) => {
                // Keep the session, draft and live event loop. A late notification
                // or an explicit history read can still confirm this submission.
                let error = delivery::delivery_error(failure);
                runtime.mark_error(&error).await;
                self.inner.event_sink.sessions_changed(project_id);
                Err(error)
            }
        }
    }

    pub async fn send(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> CoreResult<SendOutcome> {
        validate_message(text, attachments)?;
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.send(text, attachments).await
    }

    pub async fn steer(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: &str,
    ) -> CoreResult<()> {
        validate_message(text, attachments)?;
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.steer(text, attachments, expected_turn_id).await
    }

    pub async fn queue_add(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: &str,
    ) -> CoreResult<QueuedMessage> {
        validate_message(text, attachments)?;
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.queue_add(text, attachments, expected_turn_id).await
    }

    pub async fn queue_remove(&self, thread_id: &str, item_id: i64) -> CoreResult<()> {
        let gate = self.open_gate_for(thread_id);
        let _edits = gate.edits.lock().await;
        if let Some(runtime) = self.live_runtime(thread_id).await {
            runtime.queue_remove(item_id).await
        } else {
            let removed = self.inner.store.remove_queue_item(thread_id, item_id)?;
            if !removed {
                return Err(CoreError::invalid_request("Queued message was not found"));
            }
            let items = self.inner.store.list_queue(thread_id)?;
            self.emit_offline_edit(thread_id, ThreadEvent::QueueChanged { items });
            Ok(())
        }
    }

    pub async fn interrupt(&self, thread_id: &str) -> CoreResult<()> {
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.interrupt().await
    }

    pub async fn compact(&self, thread_id: &str) -> CoreResult<()> {
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.compact().await
    }

    pub async fn resync_thread(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.resync().await
    }

    pub async fn set_options(
        &self,
        thread_id: &str,
        options: ThreadOptions,
    ) -> CoreResult<ThreadOptionsUpdate> {
        let gate = self.open_gate_for(thread_id);
        // Validation is part of the edit. A later preset must not commit first
        // and then be replaced by an older request that was waiting on Codex.
        let _edits = gate.edits.lock().await;
        if options.plan_mode {
            self.ensure_plan_mode_available().await?;
        }
        if let Some(runtime) = self.live_runtime(thread_id).await {
            return runtime.set_options(options).await;
        }
        let session = self
            .inner
            .store
            .update_session_options(thread_id, &options)?;
        let seq = self.emit_offline_edit(
            thread_id,
            ThreadEvent::OptionsChanged {
                effective_model: options.model.clone(),
                effective_reasoning_effort: options.thinking.clone(),
                options,
            },
        );
        self.inner.event_sink.sessions_changed(session.project_id);
        Ok(ThreadOptionsUpdate {
            options: session.options,
            seq,
        })
    }

    fn emit_offline_edit(&self, thread_id: &str, event: ThreadEvent) -> u64 {
        let seq = self.seq_counter(thread_id).fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.event_sink.emit(CoreEvent::Thread {
            thread_id: thread_id.to_owned(),
            seq,
            event: Box::new(event),
        });
        seq
    }

    pub async fn rename(&self, thread_id: &str, name: &str) -> CoreResult<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::invalid_request("Thread title cannot be empty"));
        }
        let session = self
            .inner
            .store
            .get_session(thread_id)?
            .ok_or_else(|| CoreError::not_found("Thread", thread_id))?;
        if let Some(runtime) = self.live_runtime(thread_id).await {
            runtime.rename(name).await?;
        } else {
            self.inner.engine.rename_thread(thread_id, name).await?;
        }
        self.inner.event_sink.sessions_changed(session.project_id);
        Ok(())
    }

    pub async fn fork(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        let (session, project) = self
            .inner
            .store
            .get_session_with_project(thread_id)?
            .ok_or_else(|| CoreError::not_found("Thread", thread_id))?;
        let lifetime = self.project_lifetime(session.project_id)?;
        let response = lifetime
            .run(self.inner.engine.fork_thread(thread_id, &project.path))
            .await?;
        let new_thread_id = response.thread.id.clone();
        if new_thread_id.trim().is_empty() {
            return Err(CoreError::new(
                codes::CODEX_PROTOCOL_ERROR,
                "Codex did not return a forked thread id",
            ));
        }
        let now = mapping::now_ms();
        let forked_session = Session {
            thread_id: new_thread_id.clone(),
            project_id: session.project_id,
            forked_from: Some(thread_id.to_string()),
            created_at: now,
            archived_at: None,
            codex_archive_pending: false,
            missing: false,
            options: session.options.clone(),
            last_opened_at: None,
        };
        {
            let _guard = self.inner.runtimes.lock().await;
            lifetime.check()?;
            self.inner.store.insert_session(&forked_session)?;
        }
        let result = lifetime.run(self.open_thread(&new_thread_id)).await;
        self.inner.event_sink.sessions_changed(session.project_id);
        result
    }

    pub async fn set_goal(&self, thread_id: &str, objective: &str) -> CoreResult<ThreadGoal> {
        let objective = objective.trim();
        if objective.is_empty() {
            return Err(CoreError::invalid_request("Goal cannot be empty"));
        }
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.set_goal(objective).await
    }

    pub async fn clear_goal(&self, thread_id: &str) -> CoreResult<()> {
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.clear_goal().await
    }

    pub async fn respond(
        &self,
        thread_id: &str,
        request_id: &str,
        response: PendingResponse,
    ) -> CoreResult<()> {
        let Some(runtime) = self.live_runtime(thread_id).await else {
            return Err(CoreError::new(
                codes::APPROVAL_NOT_PENDING,
                "No pending request matches this response",
            ));
        };
        runtime.respond(request_id, response).await
    }

    pub async fn open_subagent(
        &self,
        parent_thread_id: &str,
        child_thread_id: &str,
    ) -> CoreResult<ThreadSnapshot> {
        if parent_thread_id == child_thread_id {
            return Err(CoreError::invalid_request(
                "A thread cannot be opened as its own subagent",
            ));
        }
        if self.inner.store.get_session(child_thread_id)?.is_some() {
            return Err(CoreError::invalid_request(
                "Relay root threads cannot be opened as subagents",
            ));
        }

        if self.inner.shutdown_in_progress.load(Ordering::SeqCst) {
            return Err(open_cancelled_error(
                child_thread_id,
                "Relay is shutting down",
            ));
        }
        let gate = self.open_gate_for(child_thread_id);
        let generation = gate.generation.load(Ordering::SeqCst);
        let shutdown_epoch = self.inner.shutdown_epoch.load(Ordering::SeqCst);
        let mut gate_cancel = gate.cancel.subscribe();
        let mut shutdown_cancel = self.inner.shutdown_cancel.subscribe();
        // A live child owns its registration, even when the supplied parent
        // is invalid. Validate that relationship under the child's open gate.
        // A nested parent may itself exist only in the live registry.
        let lifetime = {
            let runtimes = self.inner.runtimes.lock().await;
            let registered = runtimes
                .get(child_thread_id)
                .or_else(|| runtimes.get(parent_thread_id));
            let project_id = match registered {
                Some(runtime) => runtime.project_id.ok_or_else(ProjectLifetime::removed)?,
                None => {
                    self.inner
                        .store
                        .get_session(parent_thread_id)?
                        .ok_or_else(|| CoreError::not_found("Parent thread", parent_thread_id))?
                        .project_id
                }
            };
            self.project_lifetime(project_id)?
        };
        tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut gate_cancel, generation) => {
                Err(open_cancelled_error(child_thread_id, "Thread open was cancelled"))
            }
            _ = wait_for_generation_change(&mut shutdown_cancel, shutdown_epoch) => {
                Err(open_cancelled_error(child_thread_id, "Relay is shutting down"))
            }
            result = lifetime.run(self.open_subagent_inner(
                parent_thread_id,
                child_thread_id,
                &gate,
                generation,
                shutdown_epoch,
                &lifetime,
            )) => result,
        }
    }

    async fn open_subagent_inner(
        &self,
        parent_thread_id: &str,
        child_thread_id: &str,
        gate: &Arc<OpenGate>,
        generation: u64,
        shutdown_epoch: u64,
        lifetime: &ProjectLifetime,
    ) -> CoreResult<ThreadSnapshot> {
        let _open_guard = gate.lock.lock().await;
        if self.inner.shutdown_in_progress.load(Ordering::SeqCst)
            || !gate.is_current(generation)
            || self.inner.shutdown_epoch.load(Ordering::SeqCst) != shutdown_epoch
        {
            return Err(open_cancelled_error(
                child_thread_id,
                "Thread open was cancelled",
            ));
        }
        if let Some(runtime) = self.live_runtime(child_thread_id).await {
            if runtime.read_only && runtime.parent_thread_id.as_deref() == Some(parent_thread_id) {
                return Ok(runtime.snapshot().await);
            }
            return Err(CoreError::invalid_request(
                "Thread cannot be opened as a subagent of this parent",
            ));
        }

        let options = if let Some(parent) = self.live_runtime(parent_thread_id).await {
            parent.state.lock().await.options.clone()
        } else {
            let session = self
                .inner
                .store
                .get_session(parent_thread_id)?
                .ok_or_else(|| CoreError::not_found("Parent thread", parent_thread_id))?;
            if session.is_archived() {
                return Err(CoreError::new(
                    codes::THREAD_NOT_READY,
                    "Unarchive this thread before opening its subagents",
                ));
            }
            session.options
        };
        let project_path = lifetime.project.path.clone();
        let transport = self
            .inner
            .engine
            .spawn_initialized(Some(PathBuf::from(&project_path)))
            .await?;
        let thread = match load_readonly_thread(&transport, child_thread_id, &project_path).await {
            Ok(thread) => thread,
            Err(error) => {
                let _ = transport.close().await;
                return Err(if is_missing_error(&error) {
                    CoreError::new(
                        codes::SESSION_MISSING,
                        format!("Sub-agent thread {child_thread_id} does not exist"),
                    )
                    .with_detail(error.to_string())
                } else {
                    error
                });
            }
        };
        if thread.parent_thread_id.as_deref() != Some(parent_thread_id) {
            let _ = transport.close().await;
            return Err(CoreError::invalid_request(
                "Thread is not a subagent of the requested parent",
            ));
        }

        let runtime_state = state_from_thread(
            &thread,
            options,
            thread.model.clone(),
            thread.reasoning_effort.clone(),
            None,
            Vec::new(),
            false,
        );
        let runtime = Arc::new(ThreadRuntime::new(
            child_thread_id.to_string(),
            Some(lifetime.project.id),
            project_path,
            Some(parent_thread_id.to_string()),
            true,
            Arc::clone(&self.inner.store),
            Arc::clone(&self.inner.engine),
            Arc::clone(&self.inner.event_sink),
            Arc::new(transport),
            runtime_state,
            self.seq_counter(child_thread_id),
        ));
        let snapshot = runtime.snapshot().await;
        {
            let mut runtimes = self.inner.runtimes.lock().await;
            if self.inner.shutdown_in_progress.load(Ordering::SeqCst)
                || !gate.is_current(generation)
                || self.inner.shutdown_epoch.load(Ordering::SeqCst) != shutdown_epoch
            {
                drop(runtimes);
                let _ = runtime.transport.close().await;
                return Err(open_cancelled_error(
                    child_thread_id,
                    "Thread open was cancelled",
                ));
            }
            lifetime.check()?;
            runtimes.insert(child_thread_id.to_string(), Arc::clone(&runtime));
        }
        self.inner.event_sink.emit(CoreEvent::Thread {
            thread_id: child_thread_id.to_string(),
            seq: snapshot.seq,
            event: Box::new(ThreadEvent::Snapshot {
                snapshot: snapshot.clone(),
            }),
        });
        runtime.spawn_event_loop();
        Ok(runtime.snapshot().await)
    }

    pub async fn close_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.with_closed_thread(thread_id, async { Ok(()) }).await
    }

    // Keep subsequent opens outside the gate until the catalog mutation commits.
    pub(super) async fn with_closed_thread<T>(
        &self,
        thread_id: &str,
        work: impl Future<Output = CoreResult<T>>,
    ) -> CoreResult<T> {
        let gate = self.open_gate_for(thread_id);
        gate.cancel();
        let _open_guard = gate.lock.lock().await;
        let runtime = {
            let mut runtimes = self.inner.runtimes.lock().await;
            let runtime = runtimes.remove(thread_id);
            if let Some(runtime) = &runtime {
                runtime.closing.store(true, Ordering::SeqCst);
            }
            runtime
        };
        if let Some(runtime) = runtime {
            Self::shutdown_runtime(&runtime).await;
        }
        work.await
    }

    pub async fn close_all(&self) -> CoreResult<()> {
        let _shutdown_guard = self.inner.shutdown_lock.lock().await;
        self.inner
            .shutdown_in_progress
            .store(true, Ordering::SeqCst);
        let epoch = self.inner.shutdown_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        self.inner.shutdown_cancel.send_replace(epoch);
        let gates: Vec<Arc<OpenGate>> = {
            let gates = self.inner.open_gates.lock();
            gates.values().cloned().collect()
        };
        for gate in &gates {
            gate.cancel();
        }
        self.shutdown_runtimes().await;
        for gate in gates {
            let _gate_guard = gate.lock.lock().await;
        }
        // An open that raced with cancellation may have inserted its runtime just before
        // releasing the gate. Drain once more after every open has settled.
        self.shutdown_runtimes().await;
        self.inner
            .shutdown_in_progress
            .store(false, Ordering::SeqCst);
        Ok(())
    }

    async fn shutdown_runtimes(&self) {
        let runtimes: Vec<Arc<ThreadRuntime>> = {
            let mut guard = self.inner.runtimes.lock().await;
            let runtimes: Vec<_> = guard.drain().map(|(_, runtime)| runtime).collect();
            for runtime in &runtimes {
                runtime.closing.store(true, Ordering::SeqCst);
            }
            runtimes
        };
        Self::shutdown_group(runtimes).await;
    }

    async fn shutdown_group(runtimes: Vec<Arc<ThreadRuntime>>) {
        let mut tasks = tokio::task::JoinSet::new();
        for runtime in runtimes {
            tasks.spawn(async move {
                RuntimeService::shutdown_runtime(&runtime).await;
            });
        }
        while tasks.join_next().await.is_some() {}
    }

    pub async fn active_thread_ids(&self) -> Vec<String> {
        let runtimes = self.inner.runtimes.lock().await;
        runtimes
            .iter()
            .filter(|(_, runtime)| {
                !runtime.transport.is_closed() && !runtime.closing.load(Ordering::SeqCst)
            })
            .map(|(thread_id, _)| thread_id.clone())
            .collect()
    }

    async fn live_roots(&self, project: Option<i64>) -> Vec<Arc<ThreadRuntime>> {
        self.inner
            .runtimes
            .lock()
            .await
            .values()
            .filter(|rt| {
                !rt.read_only
                    && project.is_none_or(|id| rt.project_id == Some(id))
                    && !rt.transport.is_closed()
                    && !rt.closing.load(Ordering::SeqCst)
            })
            .cloned()
            .collect()
    }

    pub(super) async fn live_summaries(&self, project_id: i64) -> HashMap<String, LiveSummary> {
        let mut summaries = HashMap::new();
        for runtime in self.live_roots(Some(project_id)).await {
            let state = runtime.state.lock().await;
            let preview = state
                .items
                .iter()
                .find_map(|item| match &item.kind {
                    TimelineItemKind::UserMessage { text, .. } if !text.trim().is_empty() => {
                        Some(text.trim().to_owned())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            summaries.insert(
                runtime.thread_id.clone(),
                LiveSummary {
                    title: state.title.clone(),
                    preview,
                    updated_at: state
                        .items
                        .iter()
                        .rev()
                        .map(|item| item.created_at)
                        .find(|value| *value > 0),
                },
            );
        }
        summaries
    }

    pub(super) async fn live_snapshots(&self) -> Vec<ThreadSnapshot> {
        let runtimes: Vec<_> = self.inner.runtimes.lock().await.values().cloned().collect();
        let mut snapshots = Vec::with_capacity(runtimes.len());
        for runtime in runtimes {
            let snapshot = runtime.snapshot().await;
            if !runtime.closing.load(Ordering::SeqCst) && !runtime.transport.is_closed() {
                snapshots.push(snapshot);
            }
        }
        snapshots
    }

    pub async fn is_live(&self, thread_id: &str) -> bool {
        self.live_runtime(thread_id).await.is_some()
    }

    pub async fn running_thread_ids(&self) -> Vec<String> {
        let candidates: Vec<Arc<ThreadRuntime>> = {
            let runtimes = self.inner.runtimes.lock().await;
            runtimes
                .values()
                .filter(|runtime| {
                    !runtime.transport.is_closed() && !runtime.closing.load(Ordering::SeqCst)
                })
                .cloned()
                .collect()
        };
        let mut running = Vec::new();
        for runtime in candidates {
            let state = runtime.state.lock().await;
            if state.busy() {
                running.push(runtime.thread_id.clone());
            }
        }
        running
    }

    async fn shutdown_runtime(runtime: &Arc<ThreadRuntime>) {
        runtime.closing.store(true, Ordering::SeqCst);
        if !runtime.read_only {
            let has_active_turn = runtime.state.lock().await.active_turn_id.is_some();
            if has_active_turn {
                let _ = tokio::time::timeout(Duration::from_secs(2), runtime.interrupt()).await;
            }
        }
        runtime.clear_pending_for_close().await;
        runtime.mark_interrupted_for_close().await;
        runtime.transport.close().await;
    }

    pub async fn snapshot(&self, thread_id: &str) -> Option<ThreadSnapshot> {
        let runtime = self.inner.runtimes.lock().await.get(thread_id).cloned()?;
        Some(runtime.snapshot().await)
    }

    async fn ensure_runtime(&self, thread_id: &str) -> CoreResult<Arc<ThreadRuntime>> {
        if let Some(runtime) = self.live_runtime(thread_id).await {
            return Ok(runtime);
        }
        self.open_thread(thread_id).await?;
        self.live_runtime(thread_id)
            .await
            .ok_or_else(|| CoreError::not_found("Thread", thread_id))
    }

    async fn live_runtime(&self, thread_id: &str) -> Option<Arc<ThreadRuntime>> {
        let mut runtimes = self.inner.runtimes.lock().await;
        if let Some(runtime) = runtimes.get(thread_id) {
            if !runtime.transport.is_closed() && !runtime.closing.load(Ordering::SeqCst) {
                return Some(Arc::clone(runtime));
            }
            runtimes.remove(thread_id);
        }
        None
    }

    async fn ensure_plan_mode_available(&self) -> CoreResult<()> {
        let modes = self.inner.engine.list_collaboration_modes().await?;
        if presets::plan_mode_available(&modes) {
            Ok(())
        } else {
            Err(CoreError::invalid_request(
                "Plan mode is not offered by this Codex installation",
            ))
        }
    }

    fn shutdown_started(&self, epoch: u64) -> bool {
        self.inner.shutdown_in_progress.load(Ordering::SeqCst)
            || self.inner.shutdown_epoch.load(Ordering::SeqCst) != epoch
    }

    fn seq_counter(&self, thread_id: &str) -> Arc<AtomicU64> {
        let mut counters = self.inner.seq_counters.lock();
        Arc::clone(
            counters
                .entry(thread_id.to_string())
                .or_insert_with(|| Arc::new(AtomicU64::new(0))),
        )
    }

    fn open_gate_for(&self, thread_id: &str) -> Arc<OpenGate> {
        let mut gates = self.inner.open_gates.lock();
        Arc::clone(
            gates
                .entry(thread_id.to_string())
                .or_insert_with(|| Arc::new(OpenGate::new())),
        )
    }
}

impl ThreadRuntime {
    #[allow(clippy::too_many_arguments)]
    fn new(
        thread_id: String,
        project_id: Option<i64>,
        project_path: String,
        parent_thread_id: Option<String>,
        read_only: bool,
        store: Arc<Store>,
        engine: Arc<ProcessCodexEngine>,
        event_sink: Arc<dyn CoreEventSink>,
        transport: Arc<Transport>,
        mut state: RuntimeState,
        seq_counter: Arc<AtomicU64>,
    ) -> Self {
        state.seq = seq_counter.fetch_add(1, Ordering::SeqCst) + 1;
        Self {
            thread_id,
            project_id,
            project_path,
            parent_thread_id,
            read_only,
            store,
            engine,
            event_sink,
            transport,
            state: AsyncMutex::new(state),
            op: AsyncMutex::new(()),
            pending_raw: SyncMutex::new(HashMap::new()),
            closing: AtomicBool::new(false),
            seq_counter,
        }
    }

    async fn snapshot(&self) -> ThreadSnapshot {
        let state = self.state.lock().await;
        self.build_snapshot(&state)
    }

    fn build_snapshot(&self, state: &RuntimeState) -> ThreadSnapshot {
        let effective_model = state
            .options
            .model
            .clone()
            .or_else(|| state.thread_model.clone());
        let effective_reasoning_effort = state
            .options
            .thinking
            .clone()
            .or_else(|| state.thread_reasoning_effort.clone());
        ThreadSnapshot {
            thread_id: self.thread_id.clone(),
            project_id: self.project_id,
            parent_thread_id: self.parent_thread_id.clone(),
            read_only: self.read_only,
            title: state.title.clone(),
            status: state.status,
            options: state.options.clone(),
            effective_model,
            effective_reasoning_effort,
            goal: state.goal.clone(),
            items: state.items.clone(),
            pending_requests: state.pending.clone(),
            queue: state.queue.clone(),
            active_turn_id: state.active_turn_id.clone(),
            last_interrupted: state.last_interrupted,
            seq: state.seq,
        }
    }

    fn emit_thread(&self, seq: u64, event: ThreadEvent) {
        self.event_sink.emit(CoreEvent::Thread {
            thread_id: self.thread_id.clone(),
            seq,
            event: Box::new(event),
        });
    }

    fn emit_state_event(&self, state: &mut RuntimeState, event: ThreadEvent) -> u64 {
        let seq = self.seq_counter.fetch_add(1, Ordering::SeqCst) + 1;
        state.seq = seq;
        self.emit_thread(seq, event);
        seq
    }

    fn emit_notification(
        &self,
        state: &RuntimeState,
        kind: NotificationKind,
        body: String,
        request_id: Option<String>,
    ) {
        let title = state
            .title
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| match kind {
                NotificationKind::Approval => "Approval requested".to_string(),
                NotificationKind::UserInput => "Input requested".to_string(),
                NotificationKind::TurnCompleted => "Turn completed".to_string(),
                NotificationKind::TurnFailed => "Turn failed".to_string(),
            });
        self.event_sink.emit(CoreEvent::Notification {
            notification: AppNotification {
                kind,
                thread_id: self.thread_id.clone(),
                title,
                body,
                request_id,
            },
        });
    }

    fn set_status(
        &self,
        state: &mut RuntimeState,
        status: ThreadLifecycleStatus,
        active_turn_id: Option<String>,
        error: Option<String>,
    ) {
        let changed =
            state.status != status || state.active_turn_id != active_turn_id || error.is_some();
        state.status = status;
        state.active_turn_id = active_turn_id.clone();
        if changed {
            self.emit_state_event(
                state,
                ThreadEvent::StatusChanged {
                    status,
                    active_turn_id,
                    error,
                },
            );
        }
    }

    fn upsert_item(&self, state: &mut RuntimeState, mut item: TimelineItem) -> bool {
        if matches!(item.kind, TimelineItemKind::ContextCompaction)
            && let Some(position) = state.items.iter().position(|existing| {
                existing.id != item.id
                    && existing.turn_id == item.turn_id
                    && matches!(existing.kind, TimelineItemKind::ContextCompaction)
            })
        {
            let old = state.items.remove(position);
            self.emit_state_event(state, ThreadEvent::TimelineItemRemove { item_id: old.id });
        }

        if let Some(existing) = state
            .items
            .iter_mut()
            .find(|existing| existing.id == item.id)
        {
            if existing.kind == item.kind {
                return false;
            }
            item.created_at = existing.created_at;
            if item.turn_id.is_none() {
                item.turn_id = existing.turn_id.clone();
            }
            *existing = item.clone();
        } else {
            state.items.push(item.clone());
        }
        self.emit_state_event(state, ThreadEvent::TimelineItemUpsert { item });
        true
    }

    fn recompute_pending_status(&self, state: &mut RuntimeState) {
        let next = if state
            .pending
            .iter()
            .any(|pending| matches!(pending.kind, PendingRequestKind::UserInput { .. }))
        {
            ThreadLifecycleStatus::WaitingInput
        } else if !state.pending.is_empty() {
            ThreadLifecycleStatus::WaitingApproval
        } else if state.active_turn_id.is_some() {
            ThreadLifecycleStatus::Running
        } else if matches!(
            state.status,
            ThreadLifecycleStatus::WaitingApproval | ThreadLifecycleStatus::WaitingInput
        ) {
            if state.last_interrupted {
                ThreadLifecycleStatus::Interrupted
            } else if state.last_error.is_some() {
                ThreadLifecycleStatus::Error
            } else {
                ThreadLifecycleStatus::Idle
            }
        } else {
            state.status
        };
        if next != state.status {
            let active_turn_id = state.active_turn_id.clone();
            self.set_status(state, next, active_turn_id, None);
        }
    }

    fn spawn_event_loop(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let events = self.transport.events();
        tokio::spawn(async move {
            loop {
                let event = events.recv().await;
                let Some(runtime) = weak.upgrade() else {
                    break;
                };
                if runtime.closing.load(Ordering::SeqCst) {
                    break;
                }
                if matches!(&event, TransportEvent::Malformed { .. }) {
                    continue;
                }
                let _guard = runtime.op.lock().await;
                let exited = matches!(event, TransportEvent::Exited { .. });
                runtime.handle_transport_event_locked(event).await;
                if exited {
                    break;
                }
            }
        });
    }

    async fn handle_transport_event_locked(&self, event: TransportEvent) {
        match event {
            TransportEvent::Lagged { dropped } => {
                let mut state = self.state.lock().await;
                let message = format!(
                    "Codex emitted {dropped} updates faster than Relay could consume. Resyncing."
                );
                self.emit_state_event(&mut state, ThreadEvent::Notice { message });
                drop(state);
                if let Err(error) = self.resync_locked().await {
                    // A failed history read says nothing about the active turn.
                    let message = format!("Failed to refresh Codex history: {error}");
                    let mut state = self.state.lock().await;
                    self.emit_state_event(&mut state, ThreadEvent::Notice { message });
                }
            }
            TransportEvent::Notification { method, params } => {
                self.handle_notification_locked(&method, params).await;
            }
            TransportEvent::ServerRequest { id, method, params } => {
                self.handle_server_request_locked(id, method, params).await;
            }
            TransportEvent::Exited {
                exit_code,
                success,
                stderr_tail,
            } => {
                self.handle_exit_locked(exit_code, success, stderr_tail)
                    .await;
            }
            TransportEvent::Malformed { .. } => {}
        }
    }

    async fn handle_notification_locked(&self, method: &str, params: Value) {
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        if let Some(thread_id) = params.get("threadId").and_then(Value::as_str)
            && thread_id != self.thread_id
        {
            return;
        }
        let mapped = match mapping::map_notification(method, &params) {
            Ok(mapped) => mapped,
            Err(error) => {
                log::warn!("dropping invalid Codex notification {method}: {error}");
                return;
            }
        };

        match mapped {
            MappedThreadEvent::None | MappedThreadEvent::Archived(_) => {}
            MappedThreadEvent::ItemUpsert(item) => {
                let mut state = self.state.lock().await;
                self.upsert_item(&mut state, item);
            }
            MappedThreadEvent::ItemDelta { item_id, delta } => {
                let mut state = self.state.lock().await;
                let mut changed = false;
                if let Some(item) = state.items.iter_mut().find(|item| item.id == item_id) {
                    match &mut item.kind {
                        TimelineItemKind::AssistantMessage { text }
                        | TimelineItemKind::Plan { text } => {
                            text.push_str(&delta);
                            changed = true;
                        }
                        TimelineItemKind::CommandExecution { output, .. } => {
                            output.get_or_insert_with(String::new).push_str(&delta);
                            changed = true;
                        }
                        _ => {}
                    }
                }
                if changed {
                    self.emit_state_event(
                        &mut state,
                        ThreadEvent::TimelineItemDelta { item_id, delta },
                    );
                }
            }
            MappedThreadEvent::ReasoningDelta {
                item_id,
                turn_id,
                part,
                delta,
            } => {
                let mut state = self.state.lock().await;
                let updated =
                    if let Some(item) = state.items.iter_mut().find(|item| item.id == item_id) {
                        if !matches!(item.kind, TimelineItemKind::Reasoning { .. }) {
                            item.kind = TimelineItemKind::Reasoning {
                                summary: String::new(),
                                content: String::new(),
                            };
                        }
                        if let TimelineItemKind::Reasoning { summary, content } = &mut item.kind {
                            match part {
                                ReasoningPart::Summary => summary.push_str(&delta),
                                ReasoningPart::Content => content.push_str(&delta),
                            }
                        }
                        item.clone()
                    } else {
                        let mut summary = String::new();
                        let mut content = String::new();
                        match part {
                            ReasoningPart::Summary => summary.push_str(&delta),
                            ReasoningPart::Content => content.push_str(&delta),
                        }
                        let item = TimelineItem {
                            id: item_id,
                            turn_id: Some(turn_id),
                            created_at: mapping::now_ms(),
                            kind: TimelineItemKind::Reasoning { summary, content },
                        };
                        state.items.push(item.clone());
                        item
                    };
                self.emit_state_event(
                    &mut state,
                    ThreadEvent::TimelineItemUpsert { item: updated },
                );
            }
            MappedThreadEvent::FilePatch {
                item_id,
                turn_id,
                changes,
            } => {
                let mut state = self.state.lock().await;
                let created_at = state
                    .items
                    .iter()
                    .find(|item| item.id == item_id)
                    .map(|item| item.created_at)
                    .unwrap_or_else(mapping::now_ms);
                let item = TimelineItem {
                    id: item_id,
                    turn_id: Some(turn_id),
                    created_at,
                    kind: TimelineItemKind::FileChange {
                        files: mapping::map_changes(&changes),
                        status: "inProgress".to_string(),
                    },
                };
                self.upsert_item(&mut state, item);
            }
            MappedThreadEvent::TurnStarted(turn) => {
                self.record_turn_start_locked(&turn, None).await;
            }
            MappedThreadEvent::TurnCompleted(turn) => {
                self.handle_turn_completed_locked(turn).await;
            }
            MappedThreadEvent::PlanUpdated { turn_id, text } => {
                let mut state = self.state.lock().await;
                let id = state
                    .items
                    .iter()
                    .rev()
                    .find(|item| {
                        item.turn_id.as_deref() == Some(turn_id.as_str())
                            && matches!(item.kind, TimelineItemKind::Plan { .. })
                    })
                    .map(|item| item.id.clone())
                    .unwrap_or_else(|| format!("plan-{turn_id}"));
                let created_at = state
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .map(|item| item.created_at)
                    .unwrap_or_else(mapping::now_ms);
                let item = TimelineItem {
                    id,
                    turn_id: Some(turn_id),
                    created_at,
                    kind: TimelineItemKind::Plan { text },
                };
                self.upsert_item(&mut state, item);
            }
            MappedThreadEvent::ThreadStatus(status) => {
                let mut state = self.state.lock().await;
                let next = match status {
                    protocol::ThreadStatus::Active { active_flags } => {
                        if active_flags.iter().any(|flag| flag == "waitingOnUserInput") {
                            Some(ThreadLifecycleStatus::WaitingInput)
                        } else if active_flags.iter().any(|flag| flag == "waitingOnApproval") {
                            Some(ThreadLifecycleStatus::WaitingApproval)
                        } else {
                            Some(ThreadLifecycleStatus::Running)
                        }
                    }
                    protocol::ThreadStatus::Idle => Some(if state.active_turn_id.is_some() {
                        ThreadLifecycleStatus::Running
                    } else {
                        ThreadLifecycleStatus::Idle
                    }),
                    protocol::ThreadStatus::SystemError => Some(ThreadLifecycleStatus::Error),
                    protocol::ThreadStatus::NotLoaded | protocol::ThreadStatus::Unknown => None,
                };
                if let Some(next) = next {
                    let pending_status =
                        if state.pending.iter().any(|pending| {
                            matches!(pending.kind, PendingRequestKind::UserInput { .. })
                        }) {
                            Some(ThreadLifecycleStatus::WaitingInput)
                        } else if !state.pending.is_empty() {
                            Some(ThreadLifecycleStatus::WaitingApproval)
                        } else {
                            None
                        };
                    let next = if matches!(
                        next,
                        ThreadLifecycleStatus::Running | ThreadLifecycleStatus::Idle
                    ) {
                        pending_status.unwrap_or(next)
                    } else {
                        next
                    };
                    let active_turn_id = if next == ThreadLifecycleStatus::Error {
                        None
                    } else {
                        state.active_turn_id.clone()
                    };
                    if next != state.status || active_turn_id != state.active_turn_id {
                        self.set_status(&mut state, next, active_turn_id, None);
                    }
                }
            }
            MappedThreadEvent::TitleChanged(title) => {
                let mut state = self.state.lock().await;
                if state.title.as_deref() == Some(title.as_str()) {
                    return;
                }
                state.title = Some(title.clone());
                self.emit_state_event(&mut state, ThreadEvent::TitleChanged { title });
            }
            MappedThreadEvent::GoalChanged(goal) => {
                let mut state = self.state.lock().await;
                if state.goal == goal {
                    return;
                }
                state.goal = goal.clone();
                self.emit_state_event(&mut state, ThreadEvent::GoalChanged { goal });
            }
            MappedThreadEvent::PendingResolved(request_id) => {
                self.remove_pending_locked(&request_id).await;
            }
            MappedThreadEvent::Compacted { turn_id } => {
                let mut state = self.state.lock().await;
                let already_present = state.items.iter().any(|item| {
                    matches!(item.kind, TimelineItemKind::ContextCompaction)
                        && (turn_id.is_none() || item.turn_id == turn_id)
                });
                if !already_present {
                    let id = format!(
                        "compaction-{}",
                        turn_id
                            .clone()
                            .unwrap_or_else(|| mapping::now_ms().to_string())
                    );
                    let item = TimelineItem {
                        id,
                        turn_id,
                        created_at: mapping::now_ms(),
                        kind: TimelineItemKind::ContextCompaction,
                    };
                    self.upsert_item(&mut state, item);
                }
            }
            MappedThreadEvent::Error {
                message,
                will_retry,
            } => {
                let mut state = self.state.lock().await;
                if !will_retry {
                    state.last_error = Some(message.clone());
                }
                self.emit_state_event(
                    &mut state,
                    ThreadEvent::Notice {
                        message: if will_retry {
                            format!("{message} (retrying)")
                        } else {
                            message
                        },
                    },
                );
            }
        }
    }

    async fn handle_turn_completed_locked(&self, turn: protocol::Turn) {
        let final_items = mapping::map_turn_items(&turn);
        let new_status = match turn.status.as_str() {
            "interrupted" => ThreadLifecycleStatus::Interrupted,
            "failed" => ThreadLifecycleStatus::Error,
            _ => ThreadLifecycleStatus::Idle,
        };
        let error_message = turn.error.as_ref().map(|error| error.message.clone());
        let release_queue = {
            let mut state = self.state.lock().await;
            // A delayed completion must not clear the new turn or its approvals.
            if state
                .active_turn_id
                .as_deref()
                .is_some_and(|id| id != turn.id)
            {
                return;
            }
            for item in final_items {
                self.upsert_item(&mut state, item);
            }
            let release_queue = state.finish_conversation(&turn);
            let had_pending = !state.pending.is_empty();
            if had_pending {
                self.pending_raw.lock().clear();
                state.pending.clear();
                self.emit_state_event(
                    &mut state,
                    ThreadEvent::PendingRequestsChanged {
                        pending_requests: Vec::new(),
                    },
                );
            }
            state.last_interrupted = turn.status == "interrupted";
            state.last_error = error_message.clone();
            let previous_status = state.status;
            let previous_turn = state.active_turn_id.clone();
            state.status = new_status;
            state.active_turn_id = None;
            if previous_status != new_status || previous_turn.is_some() {
                self.emit_state_event(
                    &mut state,
                    ThreadEvent::StatusChanged {
                        status: new_status,
                        active_turn_id: None,
                        error: error_message.clone(),
                    },
                );
            }

            let last_assistant_text = state.items.iter().rev().find_map(|item| match &item.kind {
                TimelineItemKind::AssistantMessage { text } if !text.trim().is_empty() => {
                    Some(text.clone())
                }
                _ => None,
            });
            let body = if let Some(message) = error_message.clone() {
                message
            } else if let Some(text) = last_assistant_text {
                text.chars().take(280).collect::<String>()
            } else {
                "The turn finished.".to_string()
            };
            let kind = if new_status == ThreadLifecycleStatus::Error {
                NotificationKind::TurnFailed
            } else {
                NotificationKind::TurnCompleted
            };
            let should_notify = !self.read_only && !self.closing.load(Ordering::SeqCst);
            if should_notify {
                self.emit_notification(&state, kind, body, None);
            }
            release_queue
        };
        if release_queue {
            self.drain_queue_locked().await;
        }
        if !self.read_only
            && !self.closing.load(Ordering::SeqCst)
            && let Some(id) = self.project_id
        {
            self.event_sink.sessions_changed(id);
        }
    }

    async fn handle_server_request_locked(&self, id: RpcId, method: String, params: Value) {
        if self.closing.load(Ordering::SeqCst) {
            let _ = self
                .transport
                .respond_error(&id, -32001, "Thread runtime is closing")
                .await;
            return;
        }
        let incoming = match mapping::map_server_request(&id, &method, &params) {
            Ok(incoming) => incoming,
            Err(error) => {
                let _ = self
                    .transport
                    .respond_error(&id, -32602, &error.to_string())
                    .await;
                return;
            }
        };
        let IncomingServerRequest::Supported {
            pending,
            raw_params,
        } = incoming
        else {
            let _ = self
                .transport
                .respond_error(&id, -32601, "Method not supported by Relay")
                .await;
            return;
        };

        let request_id = pending.request_id.clone();
        self.pending_raw.lock().insert(
            request_id.clone(),
            PendingEntry {
                rpc_id: id,
                pending: pending.clone(),
                raw_params,
            },
        );

        let mut state = self.state.lock().await;
        if !state
            .pending
            .iter()
            .any(|existing| existing.request_id == request_id)
        {
            state.pending.push(pending.clone());
        }
        let pending_requests = state.pending.clone();
        self.emit_state_event(
            &mut state,
            ThreadEvent::PendingRequestsChanged { pending_requests },
        );
        self.recompute_pending_status(&mut state);
        let (kind, body) = notification_for_pending(&pending);
        self.emit_notification(&state, kind, body, Some(request_id));
    }

    async fn handle_exit_locked(
        &self,
        exit_code: Option<i32>,
        _success: bool,
        stderr_tail: String,
    ) {
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        let message = if stderr_tail.trim().is_empty() {
            format!("Codex app-server exited unexpectedly (code {exit_code:?})")
        } else {
            format!(
                "Codex app-server exited unexpectedly (code {exit_code:?}): {}",
                stderr_tail.trim()
            )
        };
        let mut state = self.state.lock().await;
        let had_active_turn = state.active_turn_id.is_some();
        let had_pending = !state.pending.is_empty();
        self.pending_raw.lock().clear();
        state.pending.clear();
        if had_pending {
            self.emit_state_event(
                &mut state,
                ThreadEvent::PendingRequestsChanged {
                    pending_requests: Vec::new(),
                },
            );
        }
        state.last_error = Some(message.clone());
        state.active_turn_id = None;
        state.status = ThreadLifecycleStatus::Error;
        self.emit_state_event(
            &mut state,
            ThreadEvent::StatusChanged {
                status: ThreadLifecycleStatus::Error,
                active_turn_id: None,
                error: Some(message.clone()),
            },
        );
        if had_active_turn {
            self.emit_notification(&state, NotificationKind::TurnFailed, message, None);
        }
    }

    async fn remove_pending_locked(&self, request_id: &str) {
        self.pending_raw.lock().remove(request_id);
        let mut state = self.state.lock().await;
        let before = state.pending.len();
        state
            .pending
            .retain(|pending| pending.request_id != request_id);
        if state.pending.len() != before {
            let pending_requests = state.pending.clone();
            self.emit_state_event(
                &mut state,
                ThreadEvent::PendingRequestsChanged { pending_requests },
            );
            self.recompute_pending_status(&mut state);
        }
    }

    async fn clear_pending_for_close(&self) {
        self.pending_raw.lock().clear();
        let mut state = self.state.lock().await;
        if !state.pending.is_empty() {
            state.pending.clear();
            self.emit_state_event(
                &mut state,
                ThreadEvent::PendingRequestsChanged {
                    pending_requests: Vec::new(),
                },
            );
        }
    }

    async fn mark_interrupted_for_close(&self) {
        let mut state = self.state.lock().await;
        if !state.busy() {
            return;
        }
        state.active_turn_id = None;
        state.status = ThreadLifecycleStatus::Interrupted;
        state.last_interrupted = true;
        state.last_error = None;
        let seq = self.seq_counter.fetch_add(1, Ordering::SeqCst) + 1;
        state.seq = seq;
        let snapshot = self.build_snapshot(&state);
        self.emit_thread(seq, ThreadEvent::Snapshot { snapshot });
    }

    async fn queue_remove(&self, item_id: i64) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        let removed = self.store.remove_queue_item(&self.thread_id, item_id)?;
        if !removed {
            return Err(CoreError::invalid_request("Queued message was not found"));
        }
        self.refresh_queue_locked().await
    }

    async fn interrupt(&self) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        let turn_id = self
            .state
            .lock()
            .await
            .active_turn_id
            .clone()
            .ok_or_else(|| CoreError::new(codes::THREAD_NOT_ACTIVE, "There is no active turn"))?;
        self.transport
            .request_value(
                "turn/interrupt",
                serde_json::to_value(TurnInterruptParams {
                    thread_id: self.thread_id.clone(),
                    turn_id,
                })?,
                Some(COMMAND_TIMEOUT),
            )
            .await?;
        Ok(())
    }

    async fn compact(&self) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        self.compact_locked().await
    }

    async fn compact_locked(&self) -> CoreResult<()> {
        let has_active_turn = self.state.lock().await.busy();
        if has_active_turn {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Wait for the current turn to finish before running /compact",
            ));
        }
        self.transport
            .request_value(
                "thread/compact/start",
                json!({ "threadId": self.thread_id }),
                Some(COMMAND_TIMEOUT),
            )
            .await?;
        Ok(())
    }

    async fn set_options(&self, options: ThreadOptions) -> CoreResult<ThreadOptionsUpdate> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return Err(CoreError::new(codes::THREAD_NOT_READY, "Thread is closing"));
        }
        let session = self
            .store
            .update_session_options(&self.thread_id, &options)?;
        let mut state = self.state.lock().await;
        state.options = options;
        let effective_model = state
            .options
            .model
            .clone()
            .or_else(|| state.thread_model.clone());
        let effective_reasoning_effort = state
            .options
            .thinking
            .clone()
            .or_else(|| state.thread_reasoning_effort.clone());
        let options_for_event = state.options.clone();
        let seq = self.emit_state_event(
            &mut state,
            ThreadEvent::OptionsChanged {
                options: options_for_event,
                effective_model,
                effective_reasoning_effort,
            },
        );
        Ok(ThreadOptionsUpdate {
            options: session.options,
            seq,
        })
    }

    async fn rename(&self, name: &str) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        self.transport
            .request_value(
                "thread/name/set",
                json!({ "threadId": self.thread_id, "name": name }),
                Some(COMMAND_TIMEOUT),
            )
            .await?;
        let mut state = self.state.lock().await;
        state.title = Some(name.to_string());
        self.emit_state_event(
            &mut state,
            ThreadEvent::TitleChanged {
                title: name.to_string(),
            },
        );
        Ok(())
    }

    async fn set_goal(&self, objective: &str) -> CoreResult<ThreadGoal> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        let response: ThreadGoalSetResponse = self
            .transport
            .request(
                "thread/goal/set",
                serde_json::to_value(goal_set_params(&self.thread_id, objective))?,
                Some(GOAL_TIMEOUT),
            )
            .await?;
        let goal = mapping::map_goal(response.goal);
        let mut state = self.state.lock().await;
        state.goal = Some(goal.clone());
        self.emit_state_event(
            &mut state,
            ThreadEvent::GoalChanged {
                goal: Some(goal.clone()),
            },
        );
        Ok(goal)
    }

    async fn clear_goal(&self) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        let _: ThreadGoalClearResponse = self
            .transport
            .request(
                "thread/goal/clear",
                json!({ "threadId": self.thread_id, "origin": "user" }),
                Some(GOAL_TIMEOUT),
            )
            .await?;
        let mut state = self.state.lock().await;
        state.goal = None;
        self.emit_state_event(&mut state, ThreadEvent::GoalChanged { goal: None });
        Ok(())
    }

    async fn resync(&self) -> CoreResult<ThreadSnapshot> {
        let _guard = self.op.lock().await;
        self.resync_locked().await
    }

    async fn resync_locked(&self) -> CoreResult<ThreadSnapshot> {
        let read: ThreadReadResponse = self
            .transport
            .request(
                "thread/read",
                json!({ "threadId": self.thread_id, "includeTurns": true }),
                Some(HISTORY_TIMEOUT),
            )
            .await?;
        let goal = if self.read_only {
            None
        } else {
            fetch_goal(&self.transport, &self.thread_id).await
        };
        let mut state = self.state.lock().await;
        state.items = mapping::map_history(&read.thread);
        if read.thread.name.is_some() {
            state.title = read.thread.name.clone();
        }
        if read.thread.model.is_some() {
            state.thread_model = read.thread.model.clone();
        }
        if read.thread.reasoning_effort.is_some() {
            state.thread_reasoning_effort = read.thread.reasoning_effort.clone();
        }
        if !self.read_only {
            state.goal = goal;
        }
        let had_active_turn = state.busy();
        let lifecycle = live_lifecycle(&read.thread, state.active_turn_id.as_deref());
        if lifecycle.active_turn_id.is_some() && !state.pending.is_empty() {
            state.status = if state
                .pending
                .iter()
                .any(|pending| matches!(pending.kind, PendingRequestKind::UserInput { .. }))
            {
                ThreadLifecycleStatus::WaitingInput
            } else {
                ThreadLifecycleStatus::WaitingApproval
            };
        } else {
            state.status = lifecycle.status;
        }
        state.active_turn_id = lifecycle.active_turn_id.clone();
        state.last_interrupted = lifecycle.last_interrupted;
        state.last_error = lifecycle.last_error;
        let turn_ended = had_active_turn && state.active_turn_id.is_none();
        let release_queue = turn_ended
            && read
                .thread
                .turns
                .last()
                .is_some_and(|turn| state.finish_conversation(turn));
        if turn_ended {
            self.pending_raw.lock().clear();
            state.pending.clear();
        }
        let seq = self.seq_counter.fetch_add(1, Ordering::SeqCst) + 1;
        state.seq = seq;
        let snapshot = self.build_snapshot(&state);
        self.emit_thread(
            seq,
            ThreadEvent::Snapshot {
                snapshot: snapshot.clone(),
            },
        );
        drop(state);
        if release_queue {
            self.drain_queue_locked().await;
        }
        Ok(snapshot)
    }

    async fn respond(&self, request_id: &str, response: PendingResponse) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        let entry = {
            let pending = self.pending_raw.lock();
            let Some(entry) = pending.get(request_id) else {
                return Err(CoreError::new(
                    codes::APPROVAL_NOT_PENDING,
                    "This request is no longer pending",
                ));
            };
            (
                entry.rpc_id.clone(),
                entry.pending.clone(),
                entry.raw_params.clone(),
            )
        };
        let payload = mapping::build_server_response(&entry.1, &entry.2, response)?;
        self.transport.respond(&entry.0, payload).await?;
        self.pending_raw.lock().remove(request_id);

        let mut state = self.state.lock().await;
        let before = state.pending.len();
        state
            .pending
            .retain(|pending| pending.request_id != request_id);
        if state.pending.len() != before {
            let pending_requests = state.pending.clone();
            self.emit_state_event(
                &mut state,
                ThreadEvent::PendingRequestsChanged { pending_requests },
            );
            self.recompute_pending_status(&mut state);
        }
        Ok(())
    }

    async fn mark_error(&self, error: &CoreError) {
        let mut state = self.state.lock().await;
        state.last_error = Some(error.to_string());
        let active_turn_id = state.active_turn_id.clone();
        self.set_status(
            &mut state,
            ThreadLifecycleStatus::Error,
            active_turn_id,
            Some(error.to_string()),
        );
    }
}

fn is_compact(text: &str, attachments: &[Attachment]) -> bool {
    attachments.is_empty() && text.trim() == "/compact"
}

fn validate_message(text: &str, attachments: &[Attachment]) -> CoreResult<()> {
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(CoreError::invalid_request(
            "A message must contain text or an attachment",
        ));
    }
    Ok(())
}

struct LifecycleState {
    status: ThreadLifecycleStatus,
    active_turn_id: Option<String>,
    last_interrupted: bool,
    last_error: Option<String>,
}

fn terminal_lifecycle(turn: Option<&protocol::Turn>) -> LifecycleState {
    match turn {
        Some(turn) => match turn.status.as_str() {
            "inProgress" | "interrupted" => LifecycleState {
                status: ThreadLifecycleStatus::Interrupted,
                active_turn_id: None,
                last_interrupted: true,
                last_error: None,
            },
            "failed" => LifecycleState {
                status: ThreadLifecycleStatus::Error,
                active_turn_id: None,
                last_interrupted: false,
                last_error: turn.error.as_ref().map(|error| error.message.clone()),
            },
            _ => LifecycleState {
                status: ThreadLifecycleStatus::Idle,
                active_turn_id: None,
                last_interrupted: false,
                last_error: None,
            },
        },
        None => LifecycleState {
            status: ThreadLifecycleStatus::Idle,
            active_turn_id: None,
            last_interrupted: false,
            last_error: None,
        },
    }
}

fn live_lifecycle(
    thread: &protocol::Thread,
    previous_active_turn_id: Option<&str>,
) -> LifecycleState {
    let last = thread.turns.last();
    match thread.status.as_ref() {
        Some(protocol::ThreadStatus::Active { active_flags }) => {
            let status = if active_flags.iter().any(|flag| flag == "waitingOnUserInput") {
                ThreadLifecycleStatus::WaitingInput
            } else if active_flags.iter().any(|flag| flag == "waitingOnApproval") {
                ThreadLifecycleStatus::WaitingApproval
            } else {
                ThreadLifecycleStatus::Running
            };
            let active_turn_id = last
                .filter(|turn| turn.status == "inProgress" && !turn.id.is_empty())
                .map(|turn| turn.id.clone())
                .or_else(|| previous_active_turn_id.map(str::to_string))
                .or_else(|| {
                    last.filter(|turn| !turn.id.is_empty())
                        .map(|turn| turn.id.clone())
                });
            LifecycleState {
                status,
                active_turn_id,
                last_interrupted: false,
                last_error: None,
            }
        }
        Some(protocol::ThreadStatus::SystemError) => LifecycleState {
            status: ThreadLifecycleStatus::Error,
            active_turn_id: None,
            last_interrupted: false,
            last_error: last
                .and_then(|turn| turn.error.as_ref())
                .map(|error| error.message.clone())
                .or_else(|| Some("Codex reported a system error".to_string())),
        },
        Some(protocol::ThreadStatus::Idle) => terminal_lifecycle(last),
        Some(protocol::ThreadStatus::NotLoaded | protocol::ThreadStatus::Unknown) | None => {
            match last {
                Some(turn) if turn.status == "inProgress" => match previous_active_turn_id {
                    Some(previous) => LifecycleState {
                        status: ThreadLifecycleStatus::Running,
                        active_turn_id: Some(previous.to_string()),
                        last_interrupted: false,
                        last_error: None,
                    },
                    None => terminal_lifecycle(last),
                },
                _ => terminal_lifecycle(last),
            }
        }
    }
}

fn state_from_thread(
    thread: &protocol::Thread,
    options: ThreadOptions,
    thread_model: Option<String>,
    thread_reasoning_effort: Option<String>,
    goal: Option<ThreadGoal>,
    queue: Vec<QueuedMessage>,
    plan_mode_active: bool,
) -> RuntimeState {
    let lifecycle = terminal_lifecycle(thread.turns.last());
    RuntimeState {
        options,
        thread_model,
        thread_reasoning_effort,
        goal,
        title: thread.name.clone(),
        items: mapping::map_history(thread),
        pending: Vec::new(),
        queue,
        status: lifecycle.status,
        active_turn_id: None,
        conversation_turn: None,
        last_interrupted: lifecycle.last_interrupted,
        last_error: lifecycle.last_error,
        plan_mode_active,
        seq: 0,
    }
}

async fn fetch_goal(transport: &Transport, thread_id: &str) -> Option<ThreadGoal> {
    let response = transport
        .request::<ThreadGoalGetResponse>(
            "thread/goal/get",
            json!({ "threadId": thread_id }),
            Some(GOAL_TIMEOUT),
        )
        .await
        .ok()?;
    response.goal.map(mapping::map_goal)
}

async fn load_readonly_thread(
    transport: &Transport,
    thread_id: &str,
    cwd: &str,
) -> CoreResult<protocol::Thread> {
    let read_result = transport
        .request::<ThreadReadResponse>(
            "thread/read",
            json!({ "threadId": thread_id, "includeTurns": true }),
            Some(HISTORY_TIMEOUT),
        )
        .await;
    if let Ok(response) = &read_result
        && !response.thread.turns.is_empty()
    {
        return Ok(response.thread.clone());
    }

    let resume_result = transport
        .request::<ThreadResumeResponse>(
            "thread/resume",
            json!({
                "threadId": thread_id,
                "cwd": cwd,
                "excludeTurns": false
            }),
            Some(OPEN_TIMEOUT),
        )
        .await;
    if let Ok(response) = resume_result {
        if !response.thread.turns.is_empty() {
            return Ok(response.thread);
        }
        if let Ok(read) = read_result {
            return Ok(read.thread);
        }
        return Ok(response.thread);
    }

    match read_result {
        Ok(read) => Ok(read.thread),
        Err(error) => Err(error),
    }
}

async fn resolve_collaboration_model(
    engine: &ProcessCodexEngine,
    preferred: Option<String>,
) -> CoreResult<String> {
    if let Some(model) = preferred.filter(|model| !model.trim().is_empty()) {
        return Ok(model);
    }
    let models = engine.list_models().await?;
    models
        .iter()
        .find(|model| model.is_default)
        .or_else(|| models.iter().find(|model| !model.hidden))
        .map(|model| {
            if model.model.trim().is_empty() {
                model.id.clone()
            } else {
                model.model.clone()
            }
        })
        .ok_or_else(|| {
            CoreError::new(
                codes::CODEX_UNAVAILABLE,
                "Codex did not advertise a model for collaboration mode",
            )
        })
}

fn notification_for_pending(pending: &PendingRequest) -> (NotificationKind, String) {
    match &pending.kind {
        PendingRequestKind::CommandApproval {
            command, reason, ..
        } => (
            NotificationKind::Approval,
            if !command.trim().is_empty() {
                command.clone()
            } else {
                reason
                    .clone()
                    .unwrap_or_else(|| "Command approval requested".to_string())
            },
        ),
        PendingRequestKind::FileChangeApproval {
            reason, grant_root, ..
        } => (
            NotificationKind::Approval,
            reason
                .clone()
                .or_else(|| grant_root.clone())
                .unwrap_or_else(|| "File change approval requested".to_string()),
        ),
        PendingRequestKind::PermissionsApproval { reason, .. } => (
            NotificationKind::Approval,
            reason
                .clone()
                .unwrap_or_else(|| "Additional permissions requested".to_string()),
        ),
        PendingRequestKind::UserInput { questions, .. } => (
            NotificationKind::UserInput,
            questions
                .first()
                .map(|question| question.question.clone())
                .unwrap_or_else(|| "Codex is waiting for your answer".to_string()),
        ),
        PendingRequestKind::McpElicitation { message, .. } => {
            (NotificationKind::Approval, message.clone())
        }
    }
}

fn is_archived_error(error: &CoreError) -> bool {
    let text = format!(
        "{} {}",
        error.message,
        error.detail.clone().unwrap_or_default()
    )
    .to_lowercase();
    text.contains("archived")
}

fn is_missing_error(error: &CoreError) -> bool {
    if error.code == codes::SESSION_MISSING {
        return true;
    }
    let text = format!(
        "{} {}",
        error.message,
        error.detail.clone().unwrap_or_default()
    );
    is_missing_thread_error_message(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archived_and_missing_errors_are_classified() {
        let archived = CoreError::new(codes::CODEX_PROTOCOL_ERROR, "thread is archived");
        assert!(is_archived_error(&archived));
        let missing = CoreError::new(codes::CODEX_PROTOCOL_ERROR, "thread not found");
        assert!(is_missing_error(&missing));
        let missing_cwd = CoreError::new(
            codes::CODEX_PROTOCOL_ERROR,
            "Codex rejected thread/resume: cwd not found",
        );
        assert!(!is_missing_error(&missing_cwd));
        let classified = CoreError::new(codes::SESSION_MISSING, "Codex rejected thread/read");
        assert!(is_missing_error(&classified));
    }
}
