use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::broadcast;

use crate::codex::ProcessCodexEngine;
use crate::core::catalog::CatalogService;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{CoreEvent, CoreEventSink, ThreadEvent};
use crate::core::model::{
    AppSettings, Attachment, CodexDefaults, CodexProbe, CollaborationModeInfo, Draft, DraftOptions,
    FileSearchResult, ModelInfo, PendingResponse, Project, QueuedMessage, SendOutcome,
    SessionSummary, SettingsUpdate, ThreadGoal, ThreadOptions, ThreadOptionsUpdate, ThreadSnapshot,
    TimelineItem,
};
use crate::core::runtime::RuntimeService;
use crate::store::Store;

#[derive(Debug, Clone)]
pub struct RelayCoreConfig {
    pub database_path: PathBuf,
    pub codex_custom_path: Option<String>,
    pub stderr_log_path: Option<PathBuf>,
}

struct BroadcastEventSink {
    sender: broadcast::Sender<CoreEvent>,
}

impl CoreEventSink for BroadcastEventSink {
    fn emit(&self, event: CoreEvent) {
        let _ = self.sender.send(event);
    }
}

/// Deep module exposed to the Tauri shell. Codex protocol details, process management,
/// persistence, and event sequencing stay behind this interface.
pub struct RelayCore {
    store: Arc<Store>,
    engine: Arc<ProcessCodexEngine>,
    catalog: Arc<CatalogService>,
    runtime: Arc<RuntimeService>,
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

    /// Test seam allowing the same RelayCore interface to run against a scripted
    /// app-server process while still using the production Store, CatalogService, and
    /// RuntimeService.
    pub fn open_with_engine(
        config: RelayCoreConfig,
        engine: Arc<ProcessCodexEngine>,
    ) -> CoreResult<Self> {
        let store = Arc::new(Store::open(&config.database_path)?);
        let persisted_settings = store.get_settings().unwrap_or_default();
        let custom_path = persisted_settings
            .codex_path
            .clone()
            .or(config.codex_custom_path.clone());
        if custom_path.is_some() {
            engine.set_custom_path(custom_path);
        }

        let (events_tx, _) = broadcast::channel(4096);
        let sink = Arc::new(BroadcastEventSink {
            sender: events_tx.clone(),
        });
        let runtime = Arc::new(RuntimeService::new(store.clone(), engine.clone(), sink));
        let catalog = runtime.catalog.clone();

        Ok(Self {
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

    pub async fn shutdown(&self) -> CoreResult<()> {
        self.runtime.close_all().await
    }

    pub async fn list_projects(&self) -> CoreResult<Vec<Project>> {
        self.catalog.projects_list()
    }

    pub async fn add_project(&self, path: &str) -> CoreResult<Project> {
        self.catalog.projects_add(path, None)
    }

    pub async fn rename_project(&self, project_id: i64, display_name: &str) -> CoreResult<Project> {
        self.catalog.projects_rename(project_id, display_name)
    }

    pub async fn remove_project(&self, project_id: i64) -> CoreResult<()> {
        self.runtime.remove_project(project_id).await
    }

    pub async fn list_sessions(
        &self,
        project_id: i64,
        include_archived: bool,
    ) -> CoreResult<Vec<SessionSummary>> {
        let live = self.runtime.live_summaries(project_id).await;
        self.catalog
            .sessions_list(project_id, include_archived, &live)
            .await
    }

    pub async fn get_draft(&self, project_id: i64) -> CoreResult<Option<Draft>> {
        self.catalog.draft_get(project_id)
    }

    pub async fn save_draft(
        &self,
        project_id: i64,
        text: &str,
        attachments: &[Attachment],
        options: Option<DraftOptions>,
    ) -> CoreResult<Draft> {
        self.catalog
            .draft_save(project_id, text, attachments, options)
    }

    pub async fn clear_draft(&self, project_id: i64) -> CoreResult<()> {
        self.catalog.draft_clear(project_id)
    }

    pub async fn codex_defaults(&self, project_id: i64) -> CoreResult<CodexDefaults> {
        let project = self.store.get_project(project_id)?;
        self.engine.read_defaults(&project.path).await
    }

    pub async fn list_models(&self) -> CoreResult<Vec<ModelInfo>> {
        self.catalog.models_list().await
    }

    pub async fn list_collaboration_modes(&self) -> CoreResult<Vec<CollaborationModeInfo>> {
        self.catalog.collaboration_modes_list().await
    }

    pub async fn search_files(
        &self,
        project_id: i64,
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>> {
        self.catalog.files_search(project_id, query).await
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

    pub async fn archive_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime
            .with_closed_thread(thread_id, self.catalog.thread_archive(thread_id))
            .await?;
        Ok(())
    }

    pub async fn unarchive_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.catalog.thread_unarchive(thread_id).await?;
        Ok(())
    }

    pub async fn cleanup_missing_thread(&self, thread_id: &str) -> CoreResult<()> {
        if self.runtime.is_live(thread_id).await {
            return Err(CoreError::invalid_request("This thread is open"));
        }
        self.catalog.cleanup_missing(thread_id).await
    }

    pub async fn delete_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.runtime
            .with_closed_thread(thread_id, self.catalog.thread_delete(thread_id))
            .await
    }

    pub async fn rename_thread(&self, thread_id: &str, name: &str) -> CoreResult<()> {
        self.runtime.rename(thread_id, name).await
    }

    pub async fn read_archived_thread(&self, thread_id: &str) -> CoreResult<Vec<TimelineItem>> {
        let (session, _) = self
            .store
            .get_session_with_project(thread_id)?
            .ok_or_else(|| CoreError::new(codes::SESSION_NOT_FOUND, "Thread was not found"))?;
        if !session.is_archived() {
            return Err(CoreError::invalid_request("Thread is not archived"));
        }
        self.engine.read_history(thread_id).await
    }

    pub async fn open_thread(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        self.runtime.open_thread(thread_id).await
    }

    pub async fn start_thread(
        &self,
        project_id: i64,
        text: &str,
        attachments: &[Attachment],
    ) -> CoreResult<ThreadSnapshot> {
        self.start_thread_with_options(project_id, text, attachments, DraftOptions::default())
            .await
    }

    pub async fn start_thread_with_options(
        &self,
        project_id: i64,
        text: &str,
        attachments: &[Attachment],
        options: DraftOptions,
    ) -> CoreResult<ThreadSnapshot> {
        self.runtime
            .start_thread_with_options(project_id, text, attachments, options)
            .await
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
