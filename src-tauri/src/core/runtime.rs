mod context;
mod delivery;
mod fork;
mod goal;
mod history;
mod independent;
mod location;
mod notifications;
mod open;

use location::{ensure_response_roots, validate_location};
use open::OpenOperation;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::{Mutex as SyncMutex, RwLock as SyncRwLock};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, RwLock, watch};

use crate::codex::engine::{HISTORY_TIMEOUT, goal_set_params, indexed_threads};
use crate::codex::mapping::{
    self, DeltaKind, IncomingServerRequest, MappedThreadEvent, ReasoningPart,
};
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
use crate::core::catalog::{ArchiveSync, CatalogService, LiveSummary};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{
    AppNotification, CoreEvent, CoreEventSink, NotificationKind, ThreadEvent,
};
use crate::core::history::{
    RequestCategory, RequestOutcome, ResolvedRequest, retain_live_details, temporary_plan_id,
};
use crate::core::model::{
    ApprovalPreset, Attachment, CodexDefaults, ConversationTarget, DeliveryIntent, Draft,
    DraftInput, ModelInfo, PendingRequest, PendingResponse, Project, ProjectSettingsUpdate,
    QueuedMessage, SendOutcome, Session, SessionLocation, SessionScope, ThreadGoal,
    ThreadLifecycleStatus, ThreadOptions, ThreadOptionsUpdate, ThreadSnapshot, TimelineItem,
    TimelineItemKind,
};
use crate::core::references;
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
    projects: SyncMutex<ProjectRegistrations>,
    open_gates: SyncMutex<HashMap<String, Arc<OpenGate>>>,
    independent: AsyncMutex<()>,
    starting_drafts: SyncMutex<Vec<(i64, Option<i64>)>>,
    shutdown_lock: AsyncMutex<()>,
    shutdown_in_progress: AtomicBool,
    shutdown_epoch: AtomicU64,
    shutdown_cancel: watch::Sender<u64>,
}

// Project first sends have no thread operation lock yet. SQLite revisions
// are unique across draft targets. Release the guard on cancellation too.
struct StartingDraft<'a> {
    pending: &'a SyncMutex<Vec<(i64, Option<i64>)>>,
    key: (i64, Option<i64>),
}

impl Drop for StartingDraft<'_> {
    fn drop(&mut self) {
        let mut pending = self.pending.lock();
        if let Some(index) = pending.iter().position(|key| *key == self.key) {
            pending.swap_remove(index);
        }
    }
}

// A nested agent's project is unknown until we can read its ancestry.
// Stamp removals so an operation can check its own project after that wait,
// without cancelling opens in unrelated projects.
#[derive(Default)]
struct ProjectRegistrations {
    revision: u64,
    registrations: HashMap<i64, watch::Sender<u64>>,
}

impl ProjectRegistrations {
    fn subscribe(&mut self, project_id: i64) -> watch::Receiver<u64> {
        self.registrations
            .entry(project_id)
            .or_insert_with(|| watch::channel(0).0)
            .subscribe()
    }

    fn remove(&mut self, project_id: i64) {
        self.revision += 1;
        self.registrations
            .insert(project_id, watch::channel(self.revision).0);
    }
}

// Dropping the project's sole sender cancels operations that have no runtime
// yet. Re-adding the same directory reuses the id but starts a new lifetime.
struct LocationLifetime {
    location: SessionLocation,
    cancel: Option<watch::Receiver<u64>>,
}

impl LocationLifetime {
    fn check_registration(&self, started: u64) -> CoreResult<()> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|cancel| *cancel.borrow() > started)
        {
            return Err(Self::removed());
        }
        self.check()
    }

    fn check(&self) -> CoreResult<()> {
        if let Some(cancel) = &self.cancel {
            cancel.has_changed().map_err(|_| Self::removed())?;
        }
        Ok(())
    }

    fn removed() -> CoreError {
        CoreError::new(codes::PROJECT_NOT_FOUND, "Project was removed")
    }

    async fn run<T>(&self, work: impl Future<Output = CoreResult<T>>) -> CoreResult<T> {
        let Some(mut cancel) = self.cancel.clone() else {
            return work.await;
        };
        tokio::select! {
            biased;
            _ = cancel.changed() => Err(Self::removed()),
            result = work => result,
        }
    }
}

struct OpenGate {
    // Acknowledgements outlive a runtime when the rollout is still lagging.
    acknowledged_inputs: SyncMutex<HashMap<String, usize>>,
    // Independent starts publish a session before registering its runtime.
    first_delivery: independent::PendingDelivery,
    lock: RwLock<()>,
    // Local edits can proceed during slow Codex I/O. Only publication must
    // be serialized with the choice between a stored and a live edit.
    publication: AsyncMutex<()>,
    // Option validation and turn starts must run in order. Queue edits do
    // not depend on validation and must stay available while it runs.
    options: AsyncMutex<()>,
    seq: AtomicU64,
    generation: AtomicU64,
    cancel: watch::Sender<u64>,
}

impl OpenGate {
    fn new() -> Self {
        let (cancel, _) = watch::channel(0);
        Self {
            acknowledged_inputs: SyncMutex::default(),
            first_delivery: independent::PendingDelivery::default(),
            lock: RwLock::new(()),
            publication: AsyncMutex::new(()),
            options: AsyncMutex::new(()),
            seq: AtomicU64::new(0),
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

fn check_options_edit(current: &ThreadOptions, next: &ThreadOptions, busy: bool) -> CoreResult<()> {
    if busy
        && (current.model != next.model
            || current.plan_mode != next.plan_mode
            || current.approval_preset != next.approval_preset)
    {
        return Err(CoreError::new(
            codes::OPTIONS_BUSY,
            "Only reasoning effort can change during a turn",
        ));
    }
    Ok(())
}

fn shutting_down_error() -> CoreError {
    CoreError::new(codes::THREAD_NOT_READY, "Relay is shutting down")
}

#[derive(Clone)]
enum ResumeDefaults {
    Unchanged,
    Pending(CodexDefaults),
    Retry,
}

struct RuntimeState {
    context: context::ContextState,
    options: ThreadOptions,
    /// A single-root start/resume can succeed on servers that omit the echo.
    runtime_roots_acknowledged: bool,
    // A resumed thread can report the previous primary's last model. Keep the
    // new defaults separate until Codex acknowledges the first delivery.
    resumed_defaults: ResumeDefaults,
    /// What Codex uses when a turn names no model: the model of the last turn.
    thread_model: Option<String>,
    thread_reasoning_effort: Option<String>,
    codex_approval_preset: Option<ApprovalPreset>,
    // Codex retains thread/turn overrides for the lifetime of this process.
    permissions_overridden: bool,
    goal: Option<ThreadGoal>,
    // Independent of Goal metadata. Even a failed goal/get on resume must
    // leave the fork waiting when the inherited Goal is observed later.
    fork_goal: goal::ForkGoal,
    title: Option<String>,
    history: history::HistoryState,
    items: Vec<TimelineItem>,
    pending: Vec<PendingRequest>,
    synced_completion: Option<SyncedCompletion>,
    queue: Vec<QueuedMessage>,
    status: ThreadLifecycleStatus,
    active_turn_id: Option<String>,
    conversation_turn: Option<String>,
    automatic_goal_turn: bool,
    // A goal update can precede its final turn/completed event.
    goal_completion_turn: Option<String>,
    last_interrupted: bool,
    last_error: Option<String>,
    plan_mode_active: bool,
    /// The models that may be at work on the turn that Relay started last.
    turn_models: Vec<Option<String>>,
    // The final queue entry leaves the list when Codex accepts it. Goal
    // continuation must still wait for that turn to finish successfully.
    queued_turn: bool,
    resume_goal: Option<goal::DeferredGoal>,
    seq: u64,
}

impl RuntimeState {
    // A known optional question can coexist with a blocking approval. It
    // does not make an active turn wait, even if Codex reports a generic flag.
    fn pending_status(&self) -> Option<ThreadLifecycleStatus> {
        use ThreadLifecycleStatus::*;
        let mut status = None;
        for request in &self.pending {
            match request.waiting_status() {
                Some(WaitingInput) => return Some(WaitingInput),
                Some(_) => status = Some(WaitingApproval),
                None => {
                    status.get_or_insert(Running);
                }
            }
        }
        status
    }
}

// A thread/read reply can get ahead of notifications waiting for the
// operation lock. Keep identifiers only until turn/completed catches up.
struct SyncedCompletion {
    id: String,
    requests: HashMap<String, RequestCategory>,
}

struct PendingEntry {
    rpc_id: RpcId,
    turn_id: Option<String>,
    pending: PendingRequest,
    raw_params: Value,
}

struct ThreadRuntime {
    thread_id: String,
    archive_sync: Arc<ArchiveSync>,
    location: SyncRwLock<SessionLocation>,
    ancestors: Vec<String>,
    read_only: bool,
    store: Arc<Store>,
    engine: Arc<ProcessCodexEngine>,
    event_sink: Arc<dyn CoreEventSink>,
    transport: Arc<Transport>,
    state: AsyncMutex<RuntimeState>,
    op: AsyncMutex<()>,
    // Queue removal only needs to exclude a queue mutation or an in-flight
    // claim. Delivery acquires op, options, then queue in that order.
    queue: AsyncMutex<()>,
    pending_raw: SyncMutex<HashMap<String, PendingEntry>>,
    closing: AtomicBool,
    gate: Arc<OpenGate>,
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
                projects: SyncMutex::new(ProjectRegistrations::default()),
                open_gates: SyncMutex::new(HashMap::new()),
                independent: AsyncMutex::new(()),
                starting_drafts: SyncMutex::default(),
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

    fn target_lifetime(&self, target: &ConversationTarget) -> CoreResult<LocationLifetime> {
        let mut projects = self.inner.projects.lock();
        let location = self.inner.store.resolve_target(target)?.ok_or_else(|| {
            CoreError::invalid_request("Independent draft has no allocated directory")
        })?;
        let cancel = location.scope.project_id().map(|id| projects.subscribe(id));
        Ok(LocationLifetime { location, cancel })
    }

    // Hold registration, pending starts and turn preparation through the
    // synchronous catalog write. Never wait on a turn that could finish
    // while the user still thinks they are changing an idle project.
    fn edit_idle_project<T>(
        &self,
        project_id: i64,
        runtimes: &HashMap<String, Arc<ThreadRuntime>>,
        edit: impl FnOnce() -> CoreResult<T>,
    ) -> CoreResult<T> {
        let busy = || CoreError::new(codes::PROJECT_BUSY, "Wait for project tasks to finish");
        let starts = self.inner.starting_drafts.lock();
        if starts.iter().any(|(id, _)| *id == project_id) {
            return Err(busy());
        }
        let mut guards = Vec::new();
        for rt in runtimes.values().filter(|rt| {
            !rt.read_only
                && rt.scope().project_id() == Some(project_id)
                && !rt.transport.is_closed()
                && !rt.closing.load(Ordering::SeqCst)
        }) {
            let options = rt.gate.options.try_lock().map_err(|_| busy())?;
            let state = rt.state.try_lock().map_err(|_| busy())?;
            if state.busy_for_edits() {
                return Err(busy());
            }
            guards.push((options, state));
        }
        edit()
    }

    pub(super) async fn update_project_settings(
        &self,
        update: &ProjectSettingsUpdate,
    ) -> CoreResult<Project> {
        let runtimes = self.inner.runtimes.lock().await;
        let current = self.inner.store.get_project(update.project_id)?;
        let name_only = current.folders.len() == update.folders.len()
            && current
                .folders
                .iter()
                .zip(&update.folders)
                .all(|(folder, edit)| {
                    edit.id.as_ref() == Some(&folder.id)
                        && edit.path == folder.path
                        && edit.primary == (folder.id == current.primary_folder_id)
                });
        let save = || self.catalog.projects_update_settings(update);
        if name_only {
            return save();
        }
        self.edit_idle_project(update.project_id, &runtimes, save)
    }

    pub(super) async fn remove_project(&self, project_id: i64) -> CoreResult<()> {
        // Registration checks its lifetime under this same lock. Either we cancel
        // an unfinished open/start or we take ownership of its registered runtime.
        let removed = {
            let mut runtimes = self.inner.runtimes.lock().await;
            let mut projects = self.inner.projects.lock();
            self.edit_idle_project(project_id, &runtimes, || {
                self.catalog.projects_remove(project_id)
            })?;
            projects.remove(project_id);
            runtimes
                .extract_if(|_, runtime| runtime.scope().project_id() == Some(project_id))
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
        let open = OpenOperation::new(self, thread_id, Vec::new())?;
        open.run(async |session| {
            if let Some(runtime) = self.live_runtime(thread_id).await {
                return Ok(self.opened_snapshot(thread_id, &runtime).await);
            }

            // A catalog read can retry a pending archive edit. It belongs to
            // the same cancellable operation as resume and registration.
            let session = self.catalog.reconcile_archive(&session.thread_id).await?;
            self.open_thread_inner(&session, &open)
                .await?
                .ok_or_else(|| {
                    self.inner.event_sink.sessions_changed(session.scope());
                    CoreError::new(
                        codes::SESSION_MISSING,
                        "Codex has no rollout for this thread",
                    )
                })
        })
        .await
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

    // None is reserved for a definitive no-rollout response to thread/resume.
    // An index miss, failed read or transport error cannot establish this.
    async fn open_thread_inner(
        &self,
        session: &Session,
        open: &OpenOperation<'_>,
    ) -> CoreResult<Option<ThreadSnapshot>> {
        let thread_id = session.thread_id.as_str();
        let location = &open.lifetime.location;
        if session.is_archived() {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Unarchive this thread before opening it",
            ));
        }
        validate_location(location)?;

        let transport = self
            .inner
            .engine
            .spawn_initialized(Some(PathBuf::from(location.checked_cwd()?)))
            .await?;

        // Initialization and archive reconciliation both yield. Recheck the directory.
        let resume_thread = async || {
            let location = open.current_location()?;
            let params = ThreadResumeParams {
                thread_id: thread_id.to_string(),
                overrides: presets::thread_overrides(&session.options),
                cwd: Some(location.cwd.clone()),
                runtime_workspace_roots: Some(location.available_roots.clone()),
                // Resume for live state only; thread/read below is the authoritative history.
                exclude_turns: Some(true),
            };
            transport
                .resume_thread(params, OPEN_TIMEOUT)
                .await
                .map(|resume| (resume, location))
        };

        let (resume, location) = match resume_thread().await {
            Ok(response) => response,
            Err(error) => {
                let _ = transport.close().await;
                if is_archived_error(&error) {
                    // A different client may have archived it since thread/list.
                    // Do not undo that decision or discard an unsynced local edit.
                    if self.inner.store.apply_external_archive(thread_id, true)? {
                        self.inner.event_sink.sessions_changed(session.scope());
                    }
                    return Err(CoreError::new(
                        codes::THREAD_NOT_READY,
                        "Unarchive this thread before opening it",
                    )
                    .with_detail(error.to_string()));
                }
                if is_missing_error(&error) {
                    self.inner.event_sink.sessions_changed(session.scope());
                    return Err(CoreError::new(
                        codes::SESSION_MISSING,
                        format!("Thread {thread_id} no longer exists in Codex"),
                    )
                    .with_detail(error.to_string()));
                }
                return Err(error);
            }
        };

        let Some(mut resume) = resume else {
            transport.close().await;
            return Ok(None);
        };
        if let Err(error) = location::ensure_response_cwd(&location, resume.cwd.as_deref()) {
            transport.close().await;
            return Err(error);
        }
        if let Err(error) =
            ensure_response_roots(&location.available_roots, &resume.runtime_workspace_roots)
        {
            let _ = transport.close().await;
            return Err(error);
        }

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
                    self.inner.event_sink.sessions_changed(session.scope());
                    return Err(CoreError::new(
                        codes::SESSION_MISSING,
                        format!("Thread {thread_id} no longer exists in Codex"),
                    )
                    .with_detail(error.to_string()));
                }
                return Err(error);
            }
        };

        if thread.turns().is_empty() && !resume.thread.turns().is_empty() {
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

        let goal = fetch_goal(&transport, thread_id).await.unwrap_or_default();
        // Revision 1 has never changed primary. Later revisions don't record
        // which primary was used by the last turn, so resolve inheritance again.
        let resumed_defaults = if location.folder_revision.is_some_and(|rev| rev > 1) {
            // History remains readable if config/read fails. Retry before
            // delivery so a transient failure can't select the old model.
            match ProcessCodexEngine::read_defaults_from(&transport, &location.cwd).await {
                Ok(defaults) => ResumeDefaults::Pending(defaults),
                Err(_) => ResumeDefaults::Retry,
            }
        } else {
            ResumeDefaults::Unchanged
        };
        let _publication = open.gate.publication.lock().await;
        let latest = self.inner.store.visible_session(thread_id)?;
        let mut queue = self.inner.store.list_queue(thread_id)?;
        if queue.first().is_some_and(|head| head.pause.is_none()) {
            // A replacement process has no matching completion for a prior
            // runtime's turn. A new manual task must not release its queue.
            self.inner
                .store
                .pause_queue(thread_id, &crate::core::model::QueuePause::Stopped)?;
            queue = self.inner.store.list_queue(thread_id)?;
        }
        let fork_awaits_input = self.inner.store.fork_awaits_input(&latest);
        let mut runtime_state = state_from_thread(
            &thread,
            latest.options.clone(),
            thread_model,
            thread_reasoning_effort,
            goal,
            queue,
            plan_mode_active,
        );
        self.inner
            .store
            .restore_resolutions(thread_id, &mut runtime_state.history.turns);
        runtime_state.restore_context(&self.inner.store, &latest);
        runtime_state.codex_approval_preset = mapping::thread_approval_hint(&resume.permissions);
        if fork_awaits_input {
            runtime_state.fork_goal = goal::ForkGoal::Waiting;
        }
        runtime_state.runtime_roots_acknowledged = !resume.runtime_workspace_roots.is_empty();
        runtime_state.resumed_defaults = resumed_defaults;

        runtime_state.permissions_overridden =
            session.options.approval_preset != ApprovalPreset::CodexDefault;
        open.register(transport, runtime_state, &location)
            .await
            .map(Some)
    }

    pub async fn start_thread(
        &self,
        target: &ConversationTarget,
        input: DraftInput,
    ) -> CoreResult<ThreadSnapshot> {
        self.start_draft(target, input, None).await
    }

    pub(crate) async fn start_draft(
        &self,
        target: &ConversationTarget,
        input: DraftInput,
        revision: Option<i64>,
    ) -> CoreResult<ThreadSnapshot> {
        let text = input.text.trim();
        let attachments = input.attachments.as_slice();
        let message = references::compose(text, &input.references)?;
        validate_message(&message, attachments)?;
        if self.inner.shutdown_in_progress.load(Ordering::SeqCst) {
            return Err(shutting_down_error());
        }
        let shutdown_epoch = self.inner.shutdown_epoch.load(Ordering::SeqCst);
        let mut shutdown_cancel = self.inner.shutdown_cancel.subscribe();
        if is_compact(&message, attachments) {
            return Err(CoreError::invalid_request(
                "Start the thread before running /compact",
            ));
        }
        if matches!(target, ConversationTarget::Session { .. }) {
            return Err(CoreError::invalid_request(
                "Cannot start an existing conversation",
            ));
        }
        if !input.references.is_empty() {
            references::check_length(&message, attachments)?;
        }
        if matches!(target, ConversationTarget::NewIndependent) {
            return self
                .start_independent(input, shutdown_epoch, revision)
                .await;
        }
        let ConversationTarget::NewProject { project_id } = target else {
            unreachable!()
        };
        let _starting = {
            let pending = &self.inner.starting_drafts;
            let key = (*project_id, revision);
            let mut starts = pending.lock();
            if revision.is_some() && starts.contains(&key) {
                return Err(CoreError::new(
                    codes::THREAD_NOT_READY,
                    "Draft submission already in progress",
                ));
            }
            starts.push(key);
            StartingDraft { pending, key }
        };
        let lifetime = self.target_lifetime(target)?;
        let location = &lifetime.location;
        validate_location(location)?;
        let submitted_draft = self.inner.store.get_draft(target)?.filter(|draft| {
            draft.input.text.trim() == text
                && draft.input.attachments == attachments
                && draft.input.references == input.references
                && revision.is_none_or(|rev| rev == draft.revision)
        });
        if let Some(draft) = &submitted_draft {
            self.inner.store.check_unsent(draft.revision)?;
        }
        if revision.is_some() {
            if submitted_draft.is_none() {
                return Err(CoreError::invalid_request(
                    "Draft changed before submission",
                ));
            }
            independent::validate_input(&input)?;
        }
        let settings = self.inner.store.get_settings()?;
        let options = input
            .options
            .resolve(settings.default_approval_preset, None);
        let (transport, plan_support) = tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut shutdown_cancel, shutdown_epoch) => {
                return Err(shutting_down_error());
            }
            result = lifetime.run(async {
                let plan_support = if options.plan_mode {
                    Some(ensure_plan_mode_available(&self.inner.engine).await?)
                } else {
                    None
                };
                let transport = self.inner.engine.spawn_initialized(Some(PathBuf::from(location.checked_cwd()?))).await?;
                Ok((transport, plan_support))
            }) => result?,
        };
        if self.shutdown_started(shutdown_epoch) {
            let _ = transport.close().await;
            return Err(shutting_down_error());
        }
        let (response, opened_location) = match lifetime
            .run(async {
                let fresh = location::opening_location(&self.inner.store, target, location)?;
                let params = thread_start_params(&fresh, &options)?;
                transport
                    .request::<ThreadStartResponse>("thread/start", params, Some(OPEN_TIMEOUT))
                    .await
                    .map(|response| (response, fresh))
            })
            .await
        {
            Ok(response) => response,
            Err(error) => {
                let _ = transport.close().await;
                return Err(error);
            }
        };
        let location = &opened_location;
        if let Err(error) = location::ensure_response_cwd(location, response.cwd.as_deref()) {
            // This reply does not establish which workspace was opened.
            // Keep the draft and leave the reported thread untouched.
            transport.close().await;
            return Err(error);
        }
        if let Err(error) =
            ensure_response_roots(&location.available_roots, &response.runtime_workspace_roots)
        {
            let _ = transport.close().await;
            if !response.thread.id.trim().is_empty() {
                let _ = self.inner.engine.delete_thread(&response.thread.id).await;
            }
            return Err(error);
        }
        let (session, mut runtime_state) = new_session_state(response, location, options);
        let thread_id = session.thread_id.clone();
        if self.shutdown_started(shutdown_epoch) {
            let _ = transport.close().await;
            let _ = self.inner.engine.delete_thread(&thread_id).await;
            return Err(shutting_down_error());
        }
        runtime_state.status = ThreadLifecycleStatus::Starting;
        let runtime = Arc::new(ThreadRuntime::new(
            self,
            thread_id.clone(),
            location,
            Vec::new(),
            transport,
            runtime_state,
            self.open_gate_for(&thread_id),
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
            event: Box::new(ThreadEvent::snapshot(initial_snapshot)),
        });
        runtime.spawn_event_loop();

        match runtime
            .start_turn_locked(
                &message,
                attachments,
                &input.references,
                plan_support,
                delivery::Source::draft(submitted_draft.as_ref().map(|d| d.revision)),
            )
            .await
        {
            Ok(_) => Ok(runtime.snapshot().await),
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
                self.inner.event_sink.sessions_changed(location.scope);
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
                self.inner.event_sink.sessions_changed(location.scope);
                Err(error)
            }
        }
    }

    pub async fn submit_draft(
        &self,
        thread_id: &str,
        revision: i64,
        intent: DeliveryIntent,
    ) -> CoreResult<SendOutcome> {
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.submit_draft(revision, intent).await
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
        let _publication = gate.publication.lock().await;
        if let Some(runtime) = self.registered_runtime(thread_id).await {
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
        let _options = gate.options.lock().await;
        // Reject locked changes before a slow Plan lookup and recheck at
        // commit. During a turn only effort can change, with no new mode
        // negotiation. Idle edits still validate the complete Plan choice.
        let busy = if let Some(runtime) = self.registered_runtime(thread_id).await {
            let state = runtime.state.lock().await;
            let busy = state.busy_for_edits() || gate.first_delivery.is_pending();
            check_options_edit(&state.options, &options, busy)?;
            busy
        } else {
            let current = self.inner.store.visible_session(thread_id)?.options;
            let busy = gate.first_delivery.is_pending();
            check_options_edit(&current, &options, busy)?;
            busy
        };
        if options.plan_mode && !busy {
            ensure_plan_mode_available(&self.inner.engine).await?;
        }
        let _publication = gate.publication.lock().await;
        if let Some(runtime) = self.registered_runtime(thread_id).await {
            let update = runtime.set_options(options, None).await?;
            if runtime.transport.is_closed() {
                self.inner.event_sink.sessions_changed(runtime.scope());
            }
            return Ok(update);
        }
        if gate.first_delivery.is_pending() {
            let current = self.inner.store.visible_session(thread_id)?.options;
            check_options_edit(&current, &options, true)?;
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
        self.inner.event_sink.sessions_changed(session.scope());
        Ok(ThreadOptionsUpdate {
            options: session.options,
            seq,
        })
    }

    fn emit_offline_edit(&self, thread_id: &str, event: ThreadEvent) -> u64 {
        let seq = self
            .open_gate_for(thread_id)
            .seq
            .fetch_add(1, Ordering::SeqCst)
            + 1;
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
        // A reopen reads the title from Codex. Keep it from replacing the
        // snapshot between the rename request and the title update.
        let gate = self.open_gate_for(thread_id);
        let _open_guard = gate.lock.read().await;
        let session = self.inner.store.visible_session(thread_id)?;
        let published = if let Some(runtime) = self.registered_runtime(thread_id).await {
            runtime.rename(name).await?
        } else {
            self.inner.engine.rename_thread(thread_id, name).await?;
            false
        };
        // A live TitleChanged already queued this title. Offline and closing
        // runtimes have no event, so queue it before SessionsChanged wakes the worker.
        if !published && let Err(error) = self.inner.store.invalidate_search(thread_id, Some(name))
        {
            log::warn!("Could not index new title: {error}");
        }
        self.inner.event_sink.sessions_changed(session.scope());
        Ok(())
    }

    pub async fn set_goal(&self, thread_id: &str, objective: &str) -> CoreResult<ThreadGoal> {
        let objective = objective.trim();
        if objective.is_empty() {
            return Err(CoreError::invalid_request("Goal cannot be empty"));
        }
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.set_goal(objective).await
    }

    pub async fn set_goal_paused(&self, thread_id: &str, paused: bool) -> CoreResult<()> {
        self.ensure_runtime(thread_id)
            .await?
            .set_goal_paused(paused)
            .await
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
        let started = self.inner.projects.lock().revision;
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

        // Only root threads have catalog rows. Retain the verified chain
        // so nested agents can share the same deletion and archive checks.
        let ancestors = {
            let runtimes = self.inner.runtimes.lock().await;
            if let Some(child) = runtimes.get(child_thread_id)
                && child.ancestors.last().map(String::as_str) != Some(parent_thread_id)
            {
                return Err(CoreError::invalid_request(
                    "Thread cannot be opened as a subagent of this parent",
                ));
            }
            let mut ancestors = runtimes
                .get(parent_thread_id)
                .map(|parent| parent.ancestors.clone())
                .unwrap_or_default();
            if ancestors.iter().any(|id| id == child_thread_id) {
                return Err(CoreError::invalid_request(
                    "A thread cannot be its own ancestor",
                ));
            }
            ancestors.push(parent_thread_id.to_owned());
            ancestors
        };
        let open = OpenOperation::new(self, child_thread_id, ancestors)?;
        open.lifetime.check_registration(started)?;
        open.run(async |root| {
            let options = if let Some(parent) = self.live_runtime(parent_thread_id).await {
                parent.state.lock().await.options.clone()
            } else if root.thread_id == parent_thread_id {
                root.options
            } else {
                return Err(CoreError::not_found("Parent thread", parent_thread_id));
            };
            if let Some(child) = self.live_runtime(child_thread_id).await {
                if child.ancestors != open.ancestors {
                    return Err(CoreError::invalid_request(
                        "Thread cannot be opened as a subagent of this parent",
                    ));
                }
                return Ok(child.snapshot().await);
            }
            self.open_subagent_inner(&open, parent_thread_id, options)
                .await
        })
        .await
    }

    async fn open_subagent_inner(
        &self,
        open: &OpenOperation<'_>,
        parent_thread_id: &str,
        options: ThreadOptions,
    ) -> CoreResult<ThreadSnapshot> {
        let child_thread_id = open.thread_id;
        let location = &open.lifetime.location;
        validate_location(location)?;
        let transport = self
            .inner
            .engine
            .spawn_initialized(Some(PathBuf::from(location.checked_cwd()?)))
            .await?;
        let (thread, location) = match load_readonly_thread(&transport, open).await {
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

        let mut runtime_state = state_from_thread(
            &thread,
            options,
            thread.model.clone(),
            thread.reasoning_effort.clone(),
            None,
            Vec::new(),
            false,
        );
        runtime_state.title = thread.agent_nickname.or(thread.name).or(thread.agent_role);
        open.register(transport, runtime_state, &location).await
    }

    pub(super) async fn archive_thread(&self, thread_id: &str) -> CoreResult<Session> {
        self.with_idle_thread(thread_id, self.catalog.thread_archive(thread_id))
            .await
    }

    // Archive and all forms of deletion may close an idle runtime, but may never cancel
    // an open, first delivery, queue drain or in-flight turn/start.
    pub(super) async fn with_idle_thread<T>(
        &self,
        thread_id: &str,
        work: impl Future<Output = CoreResult<T>>,
    ) -> CoreResult<T> {
        let starting = || {
            CoreError::new(
                codes::ARCHIVE_STARTING,
                "The conversation is starting or changing",
            )
        };
        let gate = self.open_gate_for(thread_id);
        let _open = gate.lock.try_write().map_err(|_| starting())?;
        if gate.first_delivery.is_pending() {
            return Err(starting());
        }
        self.inner.store.visible_session(thread_id)?;
        let runtime = self.registered_runtime(thread_id).await;
        let operation = match &runtime {
            Some(rt) => {
                let operation = rt.op.try_lock().map_err(|_| starting())?;
                let state = rt.state.lock().await;
                if !state.pending.is_empty()
                    || matches!(
                        state.status,
                        ThreadLifecycleStatus::WaitingInput
                            | ThreadLifecycleStatus::WaitingApproval
                    )
                {
                    return Err(CoreError::new(
                        codes::ARCHIVE_WAITING,
                        "Respond to the pending request first",
                    ));
                }
                if state.status == ThreadLifecycleStatus::Starting {
                    return Err(starting());
                }
                if state.busy_for_edits() {
                    return Err(CoreError::new(
                        codes::ARCHIVE_RUNNING,
                        "Wait for the turn to finish first",
                    ));
                }
                Some(operation)
            }
            None => None,
        };
        // Hold the operation until the runtime has been fenced and detached.
        // No new delivery can start between the check and shutdown.
        let removed = self.detach_group(thread_id).await;
        drop(operation);
        Self::shutdown_group(removed).await;
        work.await
    }

    pub(super) async fn unarchive_thread(&self, thread_id: &str) -> CoreResult<Session> {
        let gate = self.open_gate_for(thread_id);
        let _open = gate.lock.write().await;
        self.catalog.thread_unarchive(thread_id).await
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
        let _open_guard = gate.lock.write().await;
        Self::shutdown_group(self.detach_group(thread_id).await).await;
        work.await
    }

    async fn detach_group(&self, thread_id: &str) -> Vec<Arc<ThreadRuntime>> {
        let mut runtimes = self.inner.runtimes.lock().await;
        runtimes
            .extract_if(|id, runtime| {
                id == thread_id || runtime.ancestors.iter().any(|a| a == thread_id)
            })
            .map(|(_, runtime)| {
                runtime.closing.store(true, Ordering::SeqCst);
                runtime
            })
            .collect()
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
            let _gate_guard = gate.lock.write().await;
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

    async fn live_roots(&self, scope: SessionScope) -> Vec<Arc<ThreadRuntime>> {
        self.inner
            .runtimes
            .lock()
            .await
            .values()
            .filter(|rt| {
                !rt.read_only
                    && rt.scope() == scope
                    && !rt.transport.is_closed()
                    && !rt.closing.load(Ordering::SeqCst)
            })
            .cloned()
            .collect()
    }

    pub(super) async fn live_summaries(&self, scope: SessionScope) -> HashMap<String, LiveSummary> {
        let mut summaries = HashMap::new();
        for runtime in self.live_roots(scope).await {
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

    pub(super) async fn recovery_snapshots(&self) -> Vec<ThreadSnapshot> {
        let runtimes: Vec<_> = self.inner.runtimes.lock().await.values().cloned().collect();
        let mut snapshots = Vec::with_capacity(runtimes.len());
        for runtime in runtimes {
            let snapshot = runtime.snapshot().await;
            // An unexpected exit clears pending requests. Keep its final
            // snapshot recoverable until a replacement or explicit close.
            if !runtime.closing.load(Ordering::SeqCst) {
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
            if state.busy_for_edits() || runtime.gate.first_delivery.is_pending() {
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

    // Local edits must advance the same replica used for bridge recovery,
    // even after its transport has exited. Only RPCs require a live process.
    async fn registered_runtime(&self, thread_id: &str) -> Option<Arc<ThreadRuntime>> {
        self.inner
            .runtimes
            .lock()
            .await
            .get(thread_id)
            .filter(|runtime| !runtime.closing.load(Ordering::SeqCst))
            .cloned()
    }

    pub(crate) async fn inspect(
        &self,
        target: &ConversationTarget,
        query: crate::codex::inspection::Inspection,
    ) -> CoreResult<crate::codex::inspection::InspectionResult> {
        use crate::codex::inspection::inspect;
        let location = self.inner.store.resolve_target(target)?;
        let cwd = location
            .as_ref()
            .map(SessionLocation::checked_cwd)
            .transpose()?;
        if let ConversationTarget::Session { thread_id } = target
            && let Some(runtime) = self.live_runtime(thread_id).await
        {
            let context = async { runtime.state.lock().await.context.usage() };
            return inspect(&runtime.transport, query, Some(thread_id), cwd, context).await;
        }
        let transport = self
            .inner
            .engine
            .spawn_initialized(cwd.map(PathBuf::from))
            .await?;
        let context = async {
            match target {
                ConversationTarget::Session { thread_id } => {
                    context::cached(&self.inner.store, thread_id).map(|reading| reading.usage)
                }
                _ => None,
            }
        };
        let result = inspect(&transport, query, None, cwd, context).await;
        transport.close().await;
        result
    }

    async fn live_runtime(&self, thread_id: &str) -> Option<Arc<ThreadRuntime>> {
        self.registered_runtime(thread_id)
            .await
            .filter(|runtime| !runtime.transport.is_closed())
    }

    fn shutdown_started(&self, epoch: u64) -> bool {
        self.inner.shutdown_in_progress.load(Ordering::SeqCst)
            || self.inner.shutdown_epoch.load(Ordering::SeqCst) != epoch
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
    fn new(
        service: &RuntimeService,
        thread_id: String,
        location: &SessionLocation,
        ancestors: Vec<String>,
        transport: Transport,
        mut state: RuntimeState,
        gate: Arc<OpenGate>,
    ) -> Self {
        let inner = &service.inner;
        state.seq = gate.seq.fetch_add(1, Ordering::SeqCst) + 1;
        Self {
            archive_sync: service.catalog.archive_sync(&thread_id),
            thread_id,
            location: SyncRwLock::new(location.clone()),
            read_only: !ancestors.is_empty(),
            ancestors,
            store: Arc::clone(&inner.store),
            engine: Arc::clone(&inner.engine),
            event_sink: Arc::clone(&inner.event_sink),
            transport: Arc::new(transport),
            state: AsyncMutex::new(state),
            op: AsyncMutex::new(()),
            queue: AsyncMutex::new(()),
            pending_raw: SyncMutex::new(HashMap::new()),
            closing: AtomicBool::new(false),
            gate,
        }
    }

    fn location_snapshot(&self) -> SessionLocation {
        self.location.read().clone()
    }

    fn scope(&self) -> SessionScope {
        self.location.read().scope
    }

    fn directory_id(&self) -> Option<i64> {
        self.location.read().directory_id()
    }

    async fn snapshot(&self) -> ThreadSnapshot {
        let state = self.state.lock().await;
        self.build_snapshot(&state)
    }

    fn build_snapshot(&self, state: &RuntimeState) -> ThreadSnapshot {
        let location = self.location_snapshot();
        let (effective_model, effective_reasoning_effort) =
            state.effective_model_settings(&state.options);
        ThreadSnapshot {
            thread_id: self.thread_id.clone(),
            project_id: location.scope.project_id(),
            directory_id: location.directory_id(),
            folder_revision: location.folder_revision,
            project_cwd: location.scope.project_id().map(|_| location.cwd),
            parent_thread_id: self.ancestors.last().cloned(),
            read_only: self.read_only,
            title: state.title.clone(),
            status: state.status,
            options: state.options.clone(),
            effective_model,
            effective_reasoning_effort,
            codex_approval_preset: state.codex_approval_preset,
            context_usage: state.context.usage(),
            goal: state.goal.clone(),
            goal_continuation_deferred: state.goal_continuation_deferred(),
            items: state.items.clone(),
            turns: state.history.turns.clone(),
            pending_requests: state.pending.clone(),
            queue: state.queue.clone(),
            active_turn_id: state.active_turn_id.clone(),
            last_interrupted: state.last_interrupted,
            last_error: state.last_error.clone(),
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
        let seq = self.gate.seq.fetch_add(1, Ordering::SeqCst) + 1;
        state.seq = seq;
        self.emit_thread(seq, event);
        seq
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
        let turn_start = item
            .turn_id
            .as_deref()
            .map(|id| state.history.turn_start(id))
            .unwrap_or_default();
        if item.created_at == 0 {
            item.created_at = turn_start;
        }
        if matches!(item.kind, TimelineItemKind::Plan { .. })
            && let Some(turn) = item.turn_id.as_ref()
            && let placeholder = temporary_plan_id(turn)
            && item.id != placeholder
            && let Some(index) = state.items.iter().position(|existing| {
                existing.turn_id == item.turn_id
                    && existing.id == placeholder
                    && matches!(existing.kind, TimelineItemKind::Plan { .. })
            })
        {
            state.items.remove(index);
            self.emit_state_event(
                state,
                ThreadEvent::TimelineItemRemove {
                    item_id: placeholder,
                },
            );
        }
        if matches!(item.kind, TimelineItemKind::ContextCompaction)
            && !state.items.iter().any(|existing| existing.id == item.id)
        {
            // Codex reports the new usage between item/started and item/completed.
            // Only the first appearance of the compaction invalidates the old value.
            self.update_context(state, None);
            if let Some(position) = state.items.iter().position(|existing| {
                existing.turn_id == item.turn_id
                    && matches!(existing.kind, TimelineItemKind::ContextCompaction)
            }) {
                let old = state.items.remove(position);
                self.emit_state_event(state, ThreadEvent::TimelineItemRemove { item_id: old.id });
            }
        }

        if let Some(existing) = state
            .items
            .iter_mut()
            .find(|existing| existing.id == item.id)
        {
            if let Some(start) = state.history.envelope_starts.get(&item.id) {
                item.created_at = *start;
            } else if existing.created_at != 0 && existing.created_at != turn_start {
                item.created_at = existing.created_at;
            }
            if item.phase.is_none() {
                item.phase.clone_from(&existing.phase);
            }
            if existing.kind == item.kind
                && existing.created_at == item.created_at
                && existing.phase == item.phase
            {
                return false;
            }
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
        let next = if let Some(status) = state.pending_status() {
            status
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
                    runtime.state.lock().await.history.gap = true;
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
                state.history.gap = true;
                let message = format!(
                    "Codex emitted {dropped} updates faster than Relay could consume. Resyncing."
                );
                self.emit_state_event(
                    &mut state,
                    ThreadEvent::Notice {
                        message,
                        will_retry: false,
                    },
                );
                drop(state);
                if let Err(error) = self.resync_locked().await {
                    // A failed history read says nothing about the active turn.
                    let message = format!("Failed to refresh Codex history: {error}");
                    let mut state = self.state.lock().await;
                    self.emit_state_event(
                        &mut state,
                        ThreadEvent::Notice {
                            message,
                            will_retry: false,
                        },
                    );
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
        if method == "thread/tokenUsage/updated" {
            self.observe_context(&params).await;
            return;
        }
        if method == "thread/reverted" && params["threadId"].as_str() == Some(&self.thread_id) {
            let mut state = self.state.lock().await;
            state.synced_completion = None;
            self.update_context(&mut state, None);
            return;
        }
        let mapped = match mapping::map_notification(method, &params) {
            Ok(mapped) => mapped,
            Err(error) => {
                log::warn!("dropping invalid Codex notification {method}: {error}");
                self.state.lock().await.history.gap = true;
                return;
            }
        };

        match mapped {
            MappedThreadEvent::None => {}
            MappedThreadEvent::Archived(archived) => {
                if self.read_only
                    || params.get("threadId").and_then(Value::as_str) != Some(&self.thread_id)
                {
                    return;
                }
                // A queued event can be older than a successful startup retry.
                // Drop it only if Codex now lists the opposite state. A failed
                // lookup must never turn an external event into a pending edit.
                if self.archive_sync.take_verification().await
                    && indexed_threads(
                        &self.transport,
                        std::slice::from_ref(&self.thread_id),
                        !archived,
                        Duration::from_secs(2),
                    )
                    .await
                    .is_ok_and(|list| list.data.iter().any(|t| t.id == self.thread_id))
                {
                    return;
                }
                match self.store.apply_external_archive(&self.thread_id, archived) {
                    Ok(true) => {
                        let mut state = self.state.lock().await;
                        self.emit_state_event(
                            &mut state,
                            ThreadEvent::ArchivedChanged { archived },
                        );
                        self.event_sink.sessions_changed(self.scope());
                    }
                    Err(error) => log::warn!("Could not update archive state: {error}"),
                    Ok(false) => {}
                }
            }
            MappedThreadEvent::ItemUpsert {
                item,
                envelope_start,
            } => {
                let mut state = self.state.lock().await;
                if let Some(start) = envelope_start {
                    state.history.envelope_starts.insert(item.id.clone(), start);
                }
                self.upsert_item(&mut state, item);
            }
            MappedThreadEvent::ItemDelta {
                kind,
                turn_id,
                item_id,
                delta,
            } => {
                let mut state = self.state.lock().await;
                let target = state
                    .items
                    .iter_mut()
                    .find(|item| item.id == item_id && item.turn_id.as_deref() == Some(&turn_id))
                    .and_then(|item| match (kind, &mut item.kind) {
                        (DeltaKind::Reply, TimelineItemKind::AssistantMessage { text })
                        | (DeltaKind::Plan, TimelineItemKind::Plan { text }) => Some(text),
                        (DeltaKind::Command, TimelineItemKind::CommandExecution { output, .. }) => {
                            Some(output.get_or_insert_with(String::new))
                        }
                        _ => None,
                    });
                if let Some(text) = target {
                    text.push_str(&delta);
                    self.emit_state_event(
                        &mut state,
                        ThreadEvent::TimelineItemDelta { item_id, delta },
                    );
                } else {
                    state.history.gap = true;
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
                            phase: None,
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
                    phase: None,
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
            MappedThreadEvent::TurnDiff { turn_id, diff } => {
                let mut state = self.state.lock().await;
                if let Some(turn) = state
                    .history
                    .turns
                    .iter_mut()
                    .rev()
                    .find(|t| t.id == turn_id)
                {
                    turn.diff = Some(diff);
                    if turn.status != "inProgress" {
                        let turn = turn.clone();
                        self.emit_state_event(&mut state, ThreadEvent::TurnUpdated { turn });
                    }
                }
            }
            MappedThreadEvent::TurnStarted(turn) => {
                self.record_turn_start_locked(&turn, None).await;
            }
            MappedThreadEvent::TurnCompleted(turn) => {
                self.handle_turn_completed_locked(turn).await;
            }
            MappedThreadEvent::PlanUpdated { turn_id, text } => {
                let mut state = self.state.lock().await;
                let id = temporary_plan_id(&turn_id);
                // Late progress updates must not overwrite a final plan item.
                if state.items.iter().rev().any(|item| {
                    item.turn_id.as_ref() == Some(&turn_id)
                        && item.id != id
                        && matches!(item.kind, TimelineItemKind::Plan { .. })
                }) {
                    return;
                }
                let item = TimelineItem {
                    phase: None,
                    id,
                    created_at: state.history.turn_start(&turn_id),
                    turn_id: Some(turn_id),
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
                    let next = if next == ThreadLifecycleStatus::Error {
                        next
                    } else {
                        state.pending_status().unwrap_or(next)
                    };
                    let active_turn_id = if next == ThreadLifecycleStatus::Error {
                        None
                    } else {
                        state.active_turn_id.clone()
                    };
                    if next != state.status || active_turn_id != state.active_turn_id {
                        self.set_status(&mut state, next, active_turn_id, None);
                    }
                    if next == ThreadLifecycleStatus::Error {
                        drop(state);
                        if let Err(error) = self
                            .pause_queue(crate::core::model::QueuePause::Failed)
                            .await
                        {
                            log::warn!("Could not pause queue after a Codex error: {error}");
                        }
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
                if !goal
                    .as_ref()
                    .is_some_and(|g| matches!(g.status.as_str(), "paused" | "active"))
                {
                    state.resume_goal = None;
                }
                let defer = goal.as_ref().is_some_and(|g| g.status == "active")
                    && (!state.queue.is_empty() || state.queued_turn);
                self.observe_goal(
                    &mut state,
                    goal,
                    params.get("turnId").and_then(Value::as_str),
                );
                self.emit_goal_changed(&mut state);
                drop(state);
                if defer && let Err(error) = self.defer_goal_locked().await {
                    let _ = self
                        .pause_queue(crate::core::model::QueuePause::Blocked)
                        .await;
                    self.mark_error(&error).await;
                }
            }
            MappedThreadEvent::PendingResolved(request_id) => {
                self.remove_pending_locked(&request_id, RequestOutcome::Resolved)
                    .await;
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
                        phase: None,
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
                        message,
                        will_retry,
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
            if state
                .synced_completion
                .as_ref()
                .is_some_and(|sync| sync.id == turn.id)
            {
                state.synced_completion = None;
            }
            // A delayed completion must not clear the new turn or its approvals.
            if state
                .active_turn_id
                .as_deref()
                .is_some_and(|id| id != turn.id)
            {
                return;
            }
            state.history.record(&turn);
            if let Some(turn) = state.history.turns.last().cloned() {
                self.emit_state_event(&mut state, ThreadEvent::TurnUpdated { turn });
            }
            let mut order = HashMap::new();
            for (rank, item) in final_items.into_iter().enumerate() {
                order.insert(item.id.clone(), rank);
                self.upsert_item(&mut state, item);
            }
            state.history.envelope_starts.clear();
            if turn.items_view == protocol::ItemsView::Full
                && state.reconcile_order(&turn.id, &order)
            {
                let seq = self.gate.seq.fetch_add(1, Ordering::SeqCst) + 1;
                state.seq = seq;
                self.emit_thread(seq, ThreadEvent::snapshot(self.build_snapshot(&state)));
            }
            let release_queue = state.finish_conversation(&turn, &self.gate);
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

            if release_queue {
                self.notify_finished(&mut state, &turn);
            }
            release_queue
        };
        if release_queue {
            self.finish_delivery_locked(&turn.status).await;
        }
        if !self.read_only && !self.closing.load(Ordering::SeqCst) {
            self.event_sink.sessions_changed(self.scope());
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
        let mut state = self.state.lock().await;
        // MCP can omit turnId. Bind that fallback at arrival, never to a
        // different turn that happens to be active when the response arrives.
        let turn_id = if raw_params["threadId"].as_str() == Some(&self.thread_id) {
            raw_params["turnId"]
                .as_str()
                .or(state.active_turn_id.as_deref())
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
        } else {
            None
        };
        self.pending_raw.lock().insert(
            request_id.clone(),
            PendingEntry {
                rpc_id: id,
                turn_id,
                pending: pending.clone(),
                raw_params,
            },
        );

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
        if let Some(notification) =
            AppNotification::for_pending(&self.thread_id, state.title.as_deref(), &pending)
        {
            self.event_sink
                .emit(CoreEvent::Notification { notification });
        }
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
        if let Err(error) = self
            .pause_queue(crate::core::model::QueuePause::Failed)
            .await
        {
            log::warn!("Could not pause queue on process exit: {error}");
        }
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
            self.emit_notification(&state, NotificationKind::TurnFailed, message);
        }
    }

    async fn remove_pending_locked(&self, request_id: &str, outcome: RequestOutcome) {
        let mut state = self.state.lock().await;
        // A local response may be followed by serverRequest/resolved. Only
        // the first event that consumes a pending request records a result.
        let entry = self.pending_raw.lock().remove(request_id);
        let was_pending = entry.is_some();
        let (turn_id, category) = if let Some(entry) = entry {
            state.pending.retain(|p| p.request_id != request_id);
            (entry.turn_id, (&entry.pending.kind).into())
        } else if let Some(sync) = &mut state.synced_completion
            && let Some(category) = sync.requests.remove(request_id)
        {
            (Some(sync.id.clone()), category)
        } else {
            return;
        };
        if let Some(id) = turn_id {
            let resolution = ResolvedRequest { category, outcome };
            if !self.read_only
                && self
                    .store
                    .record_resolution(&self.thread_id, &id, resolution)
                    .is_err()
            {
                log::warn!("Could not save request history");
            }
            if let Some(turn) = state.history.turns.iter_mut().rev().find(|t| t.id == id) {
                turn.resolved.push(resolution);
                let turn = turn.clone();
                self.emit_state_event(&mut state, ThreadEvent::TurnUpdated { turn });
            }
        }
        if was_pending {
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
        let seq = self.gate.seq.fetch_add(1, Ordering::SeqCst) + 1;
        state.seq = seq;
        let snapshot = self.build_snapshot(&state);
        self.emit_thread(seq, ThreadEvent::snapshot(snapshot));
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
        // A racing completion can still report success after the user pressed Stop.
        self.pause_queue(crate::core::model::QueuePause::Stopped)
            .await?;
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

    // A caller may already hold an Arc when another operation archives the
    // thread. Check after acquiring op, including on external notifications.
    fn check_active(&self) -> CoreResult<()> {
        if self.closing.load(Ordering::SeqCst)
            || self.store.visible_session(&self.thread_id)?.is_archived()
        {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Restore the conversation before sending",
            ));
        }
        Ok(())
    }

    async fn compact_locked(&self) -> CoreResult<()> {
        self.check_active()?;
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
        // Compaction has no turn ID in its acknowledgement. We still hold op,
        // so its start or completion notification cannot have run yet.
        let mut state = self.state.lock().await;
        self.set_status(&mut state, ThreadLifecycleStatus::Starting, None, None);
        Ok(())
    }

    async fn set_options(
        &self,
        options: ThreadOptions,
        draft: Option<&Draft>,
    ) -> CoreResult<ThreadOptionsUpdate> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        // The caller owns gate.options. Never wait on op here: a turn
        // already holding op may be waiting for this edit to commit.
        let mut state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return Err(CoreError::new(codes::THREAD_NOT_READY, "Thread is closing"));
        }
        if draft.is_none() {
            check_options_edit(
                &state.options,
                &options,
                state.busy_for_edits() || self.gate.first_delivery.is_pending(),
            )?;
        }
        state.check_permissions(options.approval_preset)?;
        // Codex starts automatic turns without another Relay turn/start.
        // Include a Goal due to resume after the final queued turn.
        if state.options.thinking != options.thinking
            && (state.goes_on_by_itself() || (state.queued_turn && state.resume_goal.is_some()))
            && !self.transport.is_closed()
        {
            let (model, effort) = state.effective_model_settings(&options);
            drop(state);
            self.update_goal_effort(model, effort).await?;
            state = self.state.lock().await;
            self.check_active()?;
        }
        let session = self
            .store
            .apply_session_options(&self.thread_id, &options, draft)?;
        state.options = options;
        let seq = self.emit_options_changed(&mut state);
        Ok(ThreadOptionsUpdate {
            options: session.options,
            seq,
        })
    }

    fn emit_options_changed(&self, state: &mut RuntimeState) -> u64 {
        let (effective_model, effective_reasoning_effort) =
            state.effective_model_settings(&state.options);
        let options_for_event = state.options.clone();
        self.emit_state_event(
            state,
            ThreadEvent::OptionsChanged {
                options: options_for_event,
                effective_model,
                effective_reasoning_effort,
            },
        )
    }

    async fn rename(&self, name: &str) -> CoreResult<bool> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return Err(shutting_down_error());
        }
        if self.transport.is_closed() {
            self.engine.rename_thread(&self.thread_id, name).await?;
        } else {
            self.transport
                .request_value(
                    "thread/name/set",
                    json!({ "threadId": self.thread_id, "name": name }),
                    Some(COMMAND_TIMEOUT),
                )
                .await?;
        }
        let mut state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return Ok(false);
        }
        // Codex may already have published the name before replying.
        if state.title.as_deref() == Some(name) {
            return Ok(true);
        }
        state.title = Some(name.to_string());
        self.emit_state_event(
            &mut state,
            ThreadEvent::TitleChanged {
                title: name.to_string(),
            },
        );
        Ok(true)
    }

    async fn clear_goal(&self) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        self.check_active()?;
        let response: ThreadGoalClearResponse = self
            .transport
            .request(
                "thread/goal/clear",
                json!({ "threadId": self.thread_id, "origin": "user" }),
                Some(GOAL_TIMEOUT),
            )
            .await?;
        let mut state = self.state.lock().await;
        if !response.cleared && state.goal.is_some() {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Codex did not clear the goal",
            ));
        }
        state.goal = None;
        state.resume_goal = None;
        self.emit_goal_changed(&mut state);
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
            fetch_goal(&self.transport, &self.thread_id).await.ok()
        };
        let mut state = self.state.lock().await;
        state.items = mapping::map_history(&read.thread);
        let mut history = history::HistoryState::from_thread(&read.thread);
        history.gap |= state.history.gap && state.busy();
        retain_live_details(&mut history.turns, std::mem::take(&mut state.history.turns));
        if !self.read_only {
            self.store
                .restore_resolutions(&self.thread_id, &mut history.turns);
        }
        state.history = history;
        state.reconcile_context(&self.store, &self.thread_id);
        if read.thread.name.is_some() {
            state.title = read.thread.name.clone();
        }
        if read.thread.model.is_some() {
            state.thread_model = read.thread.model.clone();
        }
        if read.thread.reasoning_effort.is_some() {
            state.thread_reasoning_effort = read.thread.reasoning_effort.clone();
        }
        if let Some(goal) = goal {
            self.observe_goal(&mut state, goal, None);
        }
        let had_active_turn = state.busy();
        let lifecycle = live_lifecycle(&read.thread, state.active_turn_id.as_deref());
        state.status = if lifecycle.active_turn_id.is_some() {
            state.pending_status().unwrap_or(lifecycle.status)
        } else {
            lifecycle.status
        };
        let turn_ended = had_active_turn && lifecycle.active_turn_id.is_none();
        if turn_ended {
            let pending = std::mem::take(&mut *self.pending_raw.lock());
            state.synced_completion = state.active_turn_id.take().map(|id| {
                let requests = pending
                    .into_iter()
                    .filter(|(_, entry)| entry.turn_id.as_ref() == Some(&id))
                    .map(|(key, entry)| (key, (&entry.pending.kind).into()))
                    .collect();
                SyncedCompletion { id, requests }
            });
            state.pending.clear();
        }
        state.active_turn_id = lifecycle.active_turn_id.clone();
        state.last_interrupted = lifecycle.last_interrupted;
        state.last_error = lifecycle.last_error;
        let finished = read
            .thread
            .turns()
            .last()
            .filter(|turn| turn_ended && state.finish_conversation(turn, &self.gate));
        let seq = self.gate.seq.fetch_add(1, Ordering::SeqCst) + 1;
        state.seq = seq;
        let snapshot = self.build_snapshot(&state);
        self.emit_thread(seq, ThreadEvent::snapshot(snapshot.clone()));
        if let Some(turn) = finished {
            self.notify_finished(&mut state, turn);
        }
        drop(state);
        if let Some(turn) = finished {
            self.finish_delivery_locked(&turn.status).await;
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
        let (rpc_id, payload, outcome) = {
            let pending = self.pending_raw.lock();
            let Some(entry) = pending.get(request_id) else {
                return Err(CoreError::new(
                    codes::APPROVAL_NOT_PENDING,
                    "This request is no longer pending",
                ));
            };
            let (payload, outcome) =
                mapping::build_server_response(&entry.pending, &entry.raw_params, response)?;
            (entry.rpc_id.clone(), payload, outcome)
        };
        self.transport.respond(&rpc_id, payload).await?;
        self.remove_pending_locked(request_id, outcome).await;
        Ok(())
    }

    async fn mark_error(&self, error: &CoreError) {
        let mut state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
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
    let last = thread.turns().last();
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

fn thread_start_params(location: &SessionLocation, options: &ThreadOptions) -> CoreResult<Value> {
    validate_location(location)?;
    Ok(serde_json::to_value(ThreadStartParams {
        overrides: presets::thread_overrides(options),
        cwd: Some(location.checked_cwd()?.to_owned()),
        runtime_workspace_roots: Some(location.available_roots.clone()),
        ephemeral: None,
    })?)
}

fn new_session_state(
    response: ThreadStartResponse,
    location: &SessionLocation,
    options: ThreadOptions,
) -> (Session, RuntimeState) {
    let thread = response.thread;
    let now = mapping::now_ms();
    let session = Session {
        forked_from: thread.forked_from_id.clone(),
        last_opened_at: Some(now),
        ..Session::new(thread.id.clone(), location, options.clone(), now)
    };
    let mut state = state_from_thread(
        &thread,
        options,
        response.model.or(thread.model.clone()),
        response
            .reasoning_effort
            .or(thread.reasoning_effort.clone()),
        None,
        Vec::new(),
        false,
    );
    // A newly created thread has no unloaded prefix, even in paginated mode.
    if thread.turns().is_empty() {
        state.history = history::HistoryState::fresh();
    }
    state.codex_approval_preset = mapping::thread_approval_hint(&response.permissions);
    state.runtime_roots_acknowledged = !response.runtime_workspace_roots.is_empty();
    (session, state)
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
    let permissions_overridden = options.approval_preset != ApprovalPreset::CodexDefault;
    let lifecycle = terminal_lifecycle(thread.turns().last());
    RuntimeState {
        context: context::ContextState::default(),
        options,
        runtime_roots_acknowledged: false,
        resumed_defaults: ResumeDefaults::Unchanged,
        thread_model,
        thread_reasoning_effort,
        codex_approval_preset: None,
        permissions_overridden,
        goal,
        fork_goal: goal::ForkGoal::Released,
        title: thread.name.clone(),
        history: history::HistoryState::from_thread(thread),
        items: mapping::map_history(thread),
        pending: Vec::new(),
        synced_completion: None,
        queue,
        status: lifecycle.status,
        active_turn_id: None,
        conversation_turn: None,
        automatic_goal_turn: false,
        goal_completion_turn: None,
        last_interrupted: lifecycle.last_interrupted,
        last_error: lifecycle.last_error,
        plan_mode_active,
        turn_models: Vec::new(),
        queued_turn: false,
        resume_goal: None,
        seq: 0,
    }
}

async fn fetch_goal(transport: &Transport, thread_id: &str) -> CoreResult<Option<ThreadGoal>> {
    let response = transport
        .request::<ThreadGoalGetResponse>(
            "thread/goal/get",
            json!({ "threadId": thread_id }),
            Some(GOAL_TIMEOUT),
        )
        .await?;
    Ok(response.goal.map(mapping::map_goal))
}

async fn load_readonly_thread(
    transport: &Transport,
    open: &OpenOperation<'_>,
) -> CoreResult<(protocol::Thread, SessionLocation)> {
    let thread_id = open.thread_id;
    let read_result = transport
        .request::<ThreadReadResponse>(
            "thread/read",
            json!({ "threadId": thread_id, "includeTurns": true }),
            Some(HISTORY_TIMEOUT),
        )
        .await;
    let location = open.current_location()?;
    if let Ok(response) = &read_result
        && !response.thread.turns().is_empty()
    {
        return Ok((response.thread.clone(), location));
    }

    let resume_result = transport
        .request::<ThreadResumeResponse>(
            "thread/resume",
            serde_json::to_value(ThreadResumeParams {
                thread_id: thread_id.to_string(),
                overrides: Default::default(),
                cwd: Some(location.checked_cwd()?.to_owned()),
                runtime_workspace_roots: Some(location.available_roots.clone()),
                exclude_turns: Some(false),
            })?,
            Some(OPEN_TIMEOUT),
        )
        .await;
    if let Ok(response) = resume_result {
        location::ensure_response_cwd(&location, response.cwd.as_deref())?;
        ensure_response_roots(&location.available_roots, &response.runtime_workspace_roots)?;
        if !response.thread.turns().is_empty() {
            return Ok((response.thread, location));
        }
        if let Ok(read) = read_result {
            return Ok((read.thread, location));
        }
        return Ok((response.thread, location));
    }

    match read_result {
        Ok(read) => Ok((read.thread, location)),
        Err(error) => Err(error),
    }
}

// A successful preflight can be consumed by the first turn only.
struct PlanSupport;

async fn ensure_plan_mode_available(engine: &ProcessCodexEngine) -> CoreResult<PlanSupport> {
    let modes = engine.list_collaboration_modes().await?;
    if presets::plan_mode_available(&modes) {
        Ok(PlanSupport)
    } else {
        Err(CoreError::invalid_request(
            "Plan mode is not offered by this Codex installation",
        ))
    }
}

fn default_model_name(models: &[ModelInfo]) -> CoreResult<String> {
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
                "Codex did not advertise a default model",
            )
        })
}

fn is_archived_error(error: &CoreError) -> bool {
    let text = format!(
        "{} {}",
        error.message,
        error.detail.clone().unwrap_or_default()
    )
    .to_lowercase();
    error.code == codes::CODEX_PROTOCOL_ERROR && text.contains("thread is archived")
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
