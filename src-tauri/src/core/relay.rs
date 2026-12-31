use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::broadcast;

use crate::codex::ProcessCodexEngine;
use crate::core::catalog::CatalogService;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{CoreEvent, CoreEventSink, ThreadEvent};
use crate::core::history::{HistorySnapshot, TimelineHistory};
use crate::core::model::{
    AppSettings, Attachment, CodexDefaults, CodexProbe, CollaborationModeInfo, ConversationTarget,
    DeliveryIntent, Draft, DraftInput, FileSearchResult, ForkPoint, ModelInfo, PendingResponse,
    Project, ProjectAddResult, ProjectSettingsUpdate, QueuedMessage, ReadingState, SendOutcome,
    Session, SessionLocation, SessionScope, SessionSummary, SettingsUpdate, SidebarChange,
    SubmissionId, ThreadGoal, ThreadOptions, ThreadOptionsUpdate, ThreadSnapshot,
};
use crate::core::model::{DeliveryReceipt, QueueContext, ReceiptAction, ReceiptOutcome};
use crate::core::runtime::RuntimeService;
use crate::core::search::Indexer;
use crate::store::Store;

#[derive(Debug, Clone)]
pub struct RelayCoreConfig {
    pub database_path: PathBuf,
    pub codex_custom_path: Option<String>,
    pub stderr_log_path: Option<PathBuf>,
}

struct BroadcastEventSink {
    indexer: Arc<Indexer>,
    store: Arc<Store>,
    sender: broadcast::Sender<CoreEvent>,
}

impl CoreEventSink for BroadcastEventSink {
    fn emit(&self, event: CoreEvent) {
        self.indexer.observe(&self.store, &event);
        let _ = self.sender.send(event);
    }
}

/// Deep module exposed to the Tauri shell. Codex protocol details, process management,
/// persistence, and event sequencing stay behind this interface.
pub struct RelayCore {
    pub(super) indexer: Arc<Indexer>,
    pub(super) store: Arc<Store>,
    engine: Arc<ProcessCodexEngine>,
    catalog: Arc<CatalogService>,
    pub(super) runtime: Arc<RuntimeService>,
    events_tx: broadcast::Sender<CoreEvent>,
}

impl RelayCore {
    pub fn open(config: RelayCoreConfig) -> CoreResult<Self> {
        let mut engine = ProcessCodexEngine::new();
        if let Some(log_path) = config.stderr_log_path.clone() {
            engine = engine.with_stderr_log(log_path);
        }
        Self::open_with_engine(config, Arc::new(engine))
    }

    pub(crate) fn open_desktop(
        data: &std::path::Path,
        selection: crate::store::home::Selection,
    ) -> CoreResult<Self> {
        let store = Store::open_desktop(data, selection)?;
        let home = store
            .active_home()
            .ok_or_else(|| CoreError::internal("Missing active CODEX_HOME"))?;
        let engine = ProcessCodexEngine::new()
            .with_codex_home(home.clone())
            .with_stderr_log(data.join("logs/codex-app-server.log"));
        Self::from_store(store, Arc::new(engine), None)
    }

    /// Test seam allowing the same RelayCore interface to run against a scripted
    /// app-server process while still using the production Store, CatalogService, and
    /// RuntimeService.
    pub fn open_with_engine(
        config: RelayCoreConfig,
        engine: Arc<ProcessCodexEngine>,
    ) -> CoreResult<Self> {
        Self::from_store(
            Store::open(&config.database_path)?,
            engine,
            config.codex_custom_path,
        )
    }

    fn from_store(
        store: Store,
        engine: Arc<ProcessCodexEngine>,
        fallback_path: Option<String>,
    ) -> CoreResult<Self> {
        // Pending queue payloads belong to a single app lifetime. This also
        // removes leftovers from a crash before a runtime can observe them.
        store.discard_queues()?;
        let store = Arc::new(store);
        let custom_path = store.get_settings()?.codex_path.or(fallback_path);
        if custom_path.is_some() {
            engine.set_custom_path(custom_path);
        }

        let (events_tx, _) = broadcast::channel(4096);
        let indexer = Arc::new(Indexer::default());
        let sink = Arc::new(BroadcastEventSink {
            indexer: indexer.clone(),
            store: store.clone(),
            sender: events_tx.clone(),
        });
        let runtime = Arc::new(RuntimeService::new(store.clone(), engine.clone(), sink));
        let catalog = runtime.catalog.clone();

        Ok(Self {
            indexer,
            store,
            engine,
            catalog,
            runtime,
            events_tx,
        })
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<CoreEvent> {
        self.events_tx.subscribe()
    }

    fn emit(&self, event: CoreEvent) {
        let _ = self.events_tx.send(event);
    }

    pub async fn bootstrap(&self) {
        for error in self.catalog.reconcile_archives_on_startup().await {
            log::warn!("Archive reconciliation failed during startup: {error}");
        }
        let _ = self.probe().await;
    }

    /// Repair a lagged subscription from current and terminal state. A quiet thread
    /// may have no later delta to reveal a missing approval or resolution.
    pub(crate) async fn recover_thread_events(&self) -> Vec<CoreEvent> {
        self.runtime
            .recovery_snapshots()
            .await
            .into_iter()
            .map(|snapshot| CoreEvent::Thread {
                thread_id: snapshot.thread_id.clone(),
                seq: snapshot.seq,
                event: Box::new(ThreadEvent::snapshot(snapshot)),
            })
            .collect()
    }

    pub async fn probe(&self) -> CoreResult<CodexProbe> {
        let probe = self.engine.probe().await;
        self.emit(CoreEvent::CodexStatus {
            probe: probe.clone(),
        });
        Ok(probe)
    }

    pub async fn has_running_threads(&self) -> bool {
        !self.runtime.running_thread_ids().await.is_empty()
    }

    pub fn has_queued_messages(&self) -> bool {
        self.store.has_queued_messages().unwrap_or(true)
    }

    pub async fn needs_quit_confirmation(&self) -> bool {
        self.has_running_threads().await || self.has_queued_messages()
    }

    pub async fn shutdown(&self) -> CoreResult<()> {
        self.runtime.close_all().await?;
        self.store.discard_queues()
    }

    pub async fn list_projects(&self) -> CoreResult<Vec<Project>> {
        self.catalog.projects_list()
    }

    pub async fn add_project(
        &self,
        path: &str,
        restore_project_id: Option<i64>,
    ) -> CoreResult<ProjectAddResult> {
        self.catalog.projects_add(path, None, restore_project_id)
    }

    pub async fn rename_project(&self, project_id: i64, display_name: &str) -> CoreResult<Project> {
        self.catalog.projects_rename(project_id, display_name)
    }

    pub async fn update_project_settings(
        &self,
        update: ProjectSettingsUpdate,
    ) -> CoreResult<Project> {
        self.runtime.update_project_settings(&update).await
    }

    pub async fn remove_project(&self, project_id: i64) -> CoreResult<()> {
        self.runtime.remove_project(project_id).await
    }

    pub fn change_sidebar(&self, change: &SidebarChange) -> CoreResult<()> {
        self.catalog.change_sidebar(change)
    }

    pub fn visible_session(&self, thread_id: &str) -> CoreResult<Session> {
        self.store.visible_session(thread_id)
    }

    pub fn resolve_target(
        &self,
        target: &ConversationTarget,
    ) -> CoreResult<Option<SessionLocation>> {
        self.store.resolve_target(target)
    }

    pub async fn list_sessions(
        &self,
        scope: SessionScope,
        include_archived: bool,
    ) -> CoreResult<Vec<SessionSummary>> {
        let tickets = self.store.search_tickets(scope).unwrap_or_default();
        let live = self.runtime.live_summaries(scope).await;
        let rows = self
            .catalog
            .sessions_list(scope, include_archived, &live)
            .await?;
        let inactive = rows
            .iter()
            .filter(|row| !live.contains_key(&row.session.thread_id))
            .filter_map(|row| {
                tickets
                    .get(&row.session.thread_id)
                    .map(|ticket| (row, ticket))
            });
        match self.store.observe_metadata(inactive) {
            Ok(true) => self.indexer.wake.notify_one(),
            Err(error) => log::warn!("Could not refresh search metadata: {error}"),
            _ => {}
        }
        Ok(rows)
    }

    /// Local recovery must work even if Codex lost the thread or its cwd.
    /// Restrict reads to registrations in this home and visible projects.
    pub fn thread_unsent(&self, thread_id: &str) -> CoreResult<(Vec<Draft>, Vec<QueuedMessage>)> {
        self.store.visible_session(thread_id)?;
        let target = ConversationTarget::session(thread_id);
        let current = self.store.get_draft(&target)?;
        let mut drafts = self.store.held_drafts(&target)?;
        if let Some(draft) = current {
            drafts.retain(|row| row.revision != draft.revision);
            drafts.insert(0, draft);
        }
        Ok((drafts, self.store.list_queue(thread_id)?))
    }

    pub fn recover_unsent(&self, thread_id: &str) -> CoreResult<ConversationTarget> {
        let session = self.store.visible_session(thread_id)?;
        if !session.missing {
            return Err(CoreError::invalid_request("This thread is available again"));
        }
        let (drafts, queue) = self.thread_unsent(thread_id)?;
        let target = session
            .project_id
            .map(ConversationTarget::project)
            .unwrap_or(ConversationTarget::NewIndependent);
        let inputs = drafts
            .into_iter()
            .map(|draft| draft.input)
            .chain(queue.into_iter().map(|message| DraftInput {
                text: message.text,
                attachments: message.attachments,
                references: message.references,
                ..DraftInput::default()
            }));
        self.store.recover_inputs(&target, inputs)?;
        Ok(target)
    }

    pub fn draft_targets(&self) -> CoreResult<Vec<ConversationTarget>> {
        self.store.draft_targets()
    }

    pub fn save_reading_state(&self, thread_id: &str, reading: &ReadingState) -> CoreResult<()> {
        self.store.save_reading_state(thread_id, reading)
    }

    pub fn hold_draft(&self, target: &ConversationTarget, revision: i64) -> CoreResult<()> {
        self.store.resolve_target(target)?;
        self.store.hold_draft(target, revision)
    }

    pub fn held_drafts(&self, target: &ConversationTarget) -> CoreResult<Vec<Draft>> {
        self.store.resolve_target(target)?;
        self.store.held_drafts(target)
    }

    pub fn discard_held_draft(&self, target: &ConversationTarget, revision: i64) -> CoreResult<()> {
        self.store.resolve_target(target)?;
        self.store.discard_held_draft(target, revision)
    }

    pub async fn get_draft(&self, target: &ConversationTarget) -> CoreResult<Option<Draft>> {
        self.catalog.draft_get(target)
    }

    pub async fn save_draft(
        &self,
        target: &ConversationTarget,
        input: DraftInput,
    ) -> CoreResult<Draft> {
        self.catalog.draft_save(target, input)
    }

    pub async fn clear_draft(&self, target: &ConversationTarget) -> CoreResult<()> {
        self.catalog.draft_clear(target)
    }

    pub async fn codex_defaults(&self, target: &ConversationTarget) -> CoreResult<CodexDefaults> {
        match self.resolve_target(target)? {
            Some(location) => self.engine.read_defaults(location.checked_cwd()?).await,
            None => Ok(CodexDefaults::default()),
        }
    }

    pub async fn inspect(
        &self,
        target: &ConversationTarget,
        query: crate::codex::inspection::Inspection,
    ) -> CoreResult<crate::codex::inspection::InspectionResult> {
        self.runtime.inspect(target, query).await
    }

    pub async fn list_models(&self) -> CoreResult<Vec<ModelInfo>> {
        self.catalog.models_list().await
    }

    pub async fn list_collaboration_modes(&self) -> CoreResult<Vec<CollaborationModeInfo>> {
        self.catalog.collaboration_modes_list().await
    }

    pub async fn search_files(
        &self,
        target: &ConversationTarget,
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>> {
        self.catalog.files_search(target, query).await
    }

    pub async fn get_settings(&self) -> CoreResult<AppSettings> {
        self.catalog.settings_get()
    }

    pub async fn update_settings(&self, update: SettingsUpdate) -> CoreResult<AppSettings> {
        let previous_path = self.catalog.settings_get()?.codex_path;
        let settings = self.catalog.settings_update(&update)?;
        if previous_path != settings.codex_path {
            self.engine.set_custom_path(settings.codex_path.clone());
            let _ = self.probe().await;
        }
        Ok(settings)
    }

    pub async fn set_thread_options(
        &self,
        thread_id: &str,
        options: ThreadOptions,
    ) -> CoreResult<ThreadOptionsUpdate> {
        self.runtime.set_options(thread_id, options).await
    }

    pub fn delivery_receipts(
        &self,
        target: &ConversationTarget,
    ) -> CoreResult<Vec<DeliveryReceipt>> {
        self.store.receipts(target)
    }

    pub async fn resolve_delivery(
        &self,
        id: &str,
        action: ReceiptAction,
    ) -> CoreResult<ReceiptOutcome> {
        self.runtime.resolve_delivery(id, action).await
    }

    pub async fn pause_queue(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime.queue_pause(thread_id).await
    }

    pub async fn resume_queue(
        &self,
        thread_id: &str,
        confirmed: Option<QueueContext>,
    ) -> CoreResult<()> {
        self.runtime.queue_resume(thread_id, confirmed).await
    }

    pub async fn remove_queue_item(&self, thread_id: &str, item_id: i64) -> CoreResult<()> {
        self.runtime.queue_remove(thread_id, item_id).await
    }

    pub async fn queue_message(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: &str,
    ) -> CoreResult<QueuedMessage> {
        self.runtime
            .queue_add(thread_id, text, attachments, expected_turn_id)
            .await
    }

    pub async fn archive_thread(&self, thread_id: &str) -> CoreResult<Session> {
        self.runtime.archive_thread(thread_id).await
    }

    pub async fn unarchive_thread(&self, thread_id: &str) -> CoreResult<Session> {
        self.runtime.unarchive_thread(thread_id).await
    }

    pub async fn cleanup_missing_thread(&self, thread_id: &str) -> CoreResult<()> {
        if self.runtime.is_live(thread_id).await {
            return Err(CoreError::invalid_request("This thread is open"));
        }
        self.runtime
            .with_idle_thread(thread_id, self.catalog.cleanup_missing(thread_id))
            .await
    }

    pub async fn relocate_directory(
        &self,
        target: &ConversationTarget,
        path: &str,
        submission_id: Option<SubmissionId>,
    ) -> CoreResult<()> {
        self.runtime.relocate(target, path, submission_id).await
    }

    pub fn trash_candidate(&self, thread_id: &str) -> CoreResult<Option<String>> {
        self.store.trash_candidate(thread_id)
    }

    /// A successful delete may still have a folder the user needs to check.
    pub async fn delete_with_trash(
        &self,
        thread_id: &str,
        expected: &str,
    ) -> CoreResult<Option<String>> {
        self.runtime
            .with_idle_thread(thread_id, async {
                let session = self.store.visible_session(thread_id)?;
                let allowed = self.store.trash_candidate(thread_id)?.as_deref() == Some(expected);
                self.catalog.thread_delete(thread_id).await?;
                if allowed && let Some(id) = session.directory_id {
                    match self.store.trash_unreferenced(id, expected) {
                        Ok(()) => return Ok(None),
                        Err(error)
                            if error.code == codes::INVALID_REQUEST && error.detail.is_some() =>
                        {
                            return Ok(error.detail);
                        }
                        _ => {}
                    }
                }
                Ok(Some(expected.to_owned()))
            })
            .await
    }

    /// Bulk confirmation can predate a new turn. Check each target under
    /// the same operation guard used by archive, immediately before deletion.
    pub async fn delete_thread_if_idle(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime
            .with_idle_thread(thread_id, self.catalog.thread_delete(thread_id))
            .await
    }

    pub async fn delete_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.delete_thread_if_idle(thread_id).await
    }

    pub async fn rename_thread(&self, thread_id: &str, name: &str) -> CoreResult<()> {
        self.runtime.rename(thread_id, name).await
    }

    fn history_archive_state(&self, thread_id: &str) -> CoreResult<bool> {
        let session = self.visible_session(thread_id)?;
        if session.missing {
            return Err(CoreError::not_found("Thread", thread_id));
        }
        Ok(session.is_archived())
    }

    /// Cancellation drops the future, including the one-shot transport if paging.
    pub async fn read_history(&self, thread_id: &str) -> CoreResult<HistorySnapshot> {
        let archived = self.history_archive_state(thread_id)?;
        self.read_visible_history(thread_id, archived).await
    }

    async fn read_visible_history(
        &self,
        thread_id: &str,
        archived: bool,
    ) -> CoreResult<HistorySnapshot> {
        let history = self.runtime.history_snapshot(thread_id, archived).await?;
        if self.history_archive_state(thread_id)? != archived {
            return Err(crate::core::history::incomplete(
                "Archive state changed during read",
            ));
        }
        Ok(history)
    }

    pub async fn read_archived_thread(&self, thread_id: &str) -> CoreResult<TimelineHistory> {
        if !self.history_archive_state(thread_id)? {
            return Err(CoreError::invalid_request("Thread is not archived"));
        }
        Ok(self.read_visible_history(thread_id, true).await?.into())
    }

    pub async fn open_thread(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        self.runtime.open_thread(thread_id).await
    }

    pub async fn start_draft(
        &self,
        target: &ConversationTarget,
        input: DraftInput,
        revision: i64,
    ) -> CoreResult<ThreadSnapshot> {
        self.runtime
            .start_draft(target, input, Some(revision))
            .await
    }

    pub async fn submit_draft(
        &self,
        thread_id: &str,
        revision: i64,
        intent: DeliveryIntent,
    ) -> CoreResult<SendOutcome> {
        self.runtime.submit_draft(thread_id, revision, intent).await
    }

    pub async fn start_thread(
        &self,
        target: &ConversationTarget,
        input: DraftInput,
    ) -> CoreResult<ThreadSnapshot> {
        self.runtime.start_thread(target, input).await
    }

    pub async fn resync_thread(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        self.runtime.resync_thread(thread_id).await
    }

    pub async fn send_message(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> CoreResult<SendOutcome> {
        self.runtime.send(thread_id, text, attachments).await
    }

    pub async fn steer_message(
        &self,
        thread_id: &str,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: &str,
    ) -> CoreResult<()> {
        self.runtime
            .steer(thread_id, text, attachments, expected_turn_id)
            .await
    }

    pub async fn interrupt_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime.interrupt(thread_id).await
    }

    pub async fn fork_thread(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        self.runtime.fork(thread_id).await
    }

    pub async fn fork_thread_at(
        &self,
        thread_id: &str,
        point: ForkPoint,
    ) -> CoreResult<ThreadSnapshot> {
        self.runtime.fork_at(thread_id, Some(point)).await
    }

    pub async fn compact_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime.compact(thread_id).await
    }

    pub async fn set_goal(
        &self,
        thread_id: &str,
        objective: &str,
    ) -> CoreResult<Option<ThreadGoal>> {
        self.runtime.set_goal(thread_id, objective).await.map(Some)
    }

    pub async fn set_goal_paused(&self, thread_id: &str, paused: bool) -> CoreResult<()> {
        self.runtime.set_goal_paused(thread_id, paused).await
    }

    pub async fn clear_goal(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime.clear_goal(thread_id).await
    }

    pub async fn open_subagent(
        &self,
        parent_thread_id: &str,
        child_thread_id: &str,
    ) -> CoreResult<ThreadSnapshot> {
        self.runtime
            .open_subagent(parent_thread_id, child_thread_id)
            .await
    }

    pub async fn respond_pending(
        &self,
        thread_id: &str,
        request_id: &str,
        response: PendingResponse,
    ) -> CoreResult<()> {
        self.runtime.respond(thread_id, request_id, response).await
    }
}
