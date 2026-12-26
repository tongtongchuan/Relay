use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex as SyncMutex;
use tokio::sync::Mutex as AsyncMutex;

use crate::codex::CodexCatalog;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{CatalogKind, CoreEvent, CoreEventSink};
use crate::core::model::{
    CollaborationModeInfo, ConversationTarget, Draft, DraftInput, FileSearchResult, ModelInfo,
    Project, ProjectAddResult, ProjectSettingsUpdate, Session, SessionScope, SessionSummary,
    SettingsUpdate, SidebarChange, ThreadMetadata,
};
use crate::store::Store;

const CODEX_LIST_CHUNK_SIZE: usize = 100;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub(super) fn fallback_title(preview: &str) -> String {
    let Some(first_line) = preview.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return String::new();
    };
    let char_count = first_line.chars().count();
    if char_count <= 80 {
        first_line.to_string()
    } else {
        let truncated: String = first_line.chars().take(80).collect();
        format!("{truncated}…")
    }
}

fn summary_from_metadata(session: Session, metadata: Option<&ThreadMetadata>) -> SessionSummary {
    match metadata {
        Some(metadata) => {
            // Catalog previews can flatten or truncate Relay's trailing file
            // markers. Drop them before clipping a fallback to 80 characters.
            let preview = metadata
                .preview
                .split_once("[Attachment: ")
                .map_or(metadata.preview.as_str(), |(prose, _)| prose)
                .trim();
            let title = metadata
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| fallback_title(preview));
            SessionSummary {
                session,
                title,
                preview: preview.to_owned(),
                updated_at: Some(metadata.updated_at),
                codex_status: (!metadata.status.trim().is_empty()).then(|| metadata.status.clone()),
            }
        }
        None => SessionSummary {
            codex_status: session.missing.then(|| "missing".to_string()),
            session,
            title: String::new(),
            preview: String::new(),
            updated_at: None,
        },
    }
}

/// Only the sidebar fields are copied out of live runtimes.
pub struct LiveSummary {
    pub title: Option<String>,
    pub preview: String,
    pub updated_at: Option<i64>,
}

impl LiveSummary {
    fn summary(&self, session: Session) -> SessionSummary {
        SessionSummary {
            updated_at: self.updated_at.or(Some(session.created_at)),
            session,
            title: self
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| fallback_title(&self.preview)),
            preview: self.preview.clone(),
            codex_status: None,
        }
    }
}

#[derive(Default)]
pub(super) struct ArchiveSync {
    write: AsyncMutex<()>,
    corrected: AtomicBool,
}

impl ArchiveSync {
    // Only a correction during this runtime's lifetime can have overtaken a
    // live notification. Ordinary events require no extra catalog read.
    pub(super) fn take_correction(&self) -> bool {
        self.corrected.swap(false, Ordering::SeqCst)
    }
}

/// Coordinates Relay-owned catalog state with the Codex catalog adapter.
pub struct CatalogService {
    store: Arc<Store>,
    codex: Arc<dyn CodexCatalog>,
    events: Arc<dyn CoreEventSink>,
    archive_locks: SyncMutex<HashMap<String, Arc<ArchiveSync>>>,
}

impl CatalogService {
    pub fn new(
        store: Arc<Store>,
        codex: Arc<dyn CodexCatalog>,
        events: Arc<dyn CoreEventSink>,
    ) -> Self {
        Self {
            store,
            codex,
            events,
            archive_locks: SyncMutex::default(),
        }
    }

    // Startup corrections run outside runtime open gates. Serialize the local
    // decision, Codex write and pending flag together for each affected thread.
    pub(super) fn archive_sync(&self, thread_id: &str) -> Arc<ArchiveSync> {
        let mut locks = self.archive_locks.lock();
        locks.retain(|_, sync| Arc::strong_count(sync) > 1);
        locks.entry(thread_id.to_owned()).or_default().clone()
    }

    fn emit_catalog(&self, catalog: CatalogKind) {
        self.events.emit(CoreEvent::CatalogChanged { catalog });
    }

    pub fn projects_list(&self) -> CoreResult<Vec<Project>> {
        self.store.list_projects()
    }

    pub fn projects_add(
        &self,
        path: &str,
        display_name: Option<&str>,
        restore_project_id: Option<i64>,
    ) -> CoreResult<ProjectAddResult> {
        let result = self
            .store
            .add_project(path, display_name, restore_project_id, now_ms())?;
        if let ProjectAddResult::Added { project } = &result {
            self.emit_catalog(CatalogKind::Projects);
            self.events.sessions_changed(SessionScope::Project {
                project_id: project.id,
            });
        }
        Ok(result)
    }

    pub fn projects_update_settings(&self, update: &ProjectSettingsUpdate) -> CoreResult<Project> {
        let project = self.store.update_project_settings(update)?;
        self.emit_catalog(CatalogKind::Projects);
        self.events.sessions_changed(SessionScope::Project {
            project_id: project.id,
        });
        Ok(project)
    }

    pub fn projects_rename(&self, project_id: i64, display_name: &str) -> CoreResult<Project> {
        let display_name = display_name.trim();
        if display_name.is_empty() {
            return Err(CoreError::invalid_request(
                "Project display name must not be empty",
            ));
        }
        let project = self.store.rename_project(project_id, display_name)?;
        self.emit_catalog(CatalogKind::Projects);
        Ok(project)
    }

    pub fn change_sidebar(&self, change: &SidebarChange) -> CoreResult<()> {
        let scopes = self.store.change_sidebar(change)?;
        if matches!(change, SidebarChange::MoveProject { .. }) {
            self.emit_catalog(CatalogKind::Projects);
        }
        for scope in scopes {
            self.events.sessions_changed(scope);
        }
        Ok(())
    }

    pub fn projects_remove(&self, project_id: i64) -> CoreResult<()> {
        self.store.get_project(project_id)?;
        self.store.remove_project(project_id)?;
        self.emit_catalog(CatalogKind::Projects);
        self.events
            .sessions_changed(SessionScope::Project { project_id });
        Ok(())
    }

    /// An index miss is inconclusive. Only a direct read can confirm absence.
    async fn verify_thread(&self, id: &str) -> CoreResult<Option<ThreadMetadata>> {
        match self.codex.read_thread_metadata(id).await {
            Ok(metadata) => Ok(Some(metadata)),
            Err(error) if error.code == codes::SESSION_MISSING => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn sessions_list(
        &self,
        scope: SessionScope,
        include_archived: bool,
        live: &HashMap<String, LiveSummary>,
    ) -> CoreResult<Vec<SessionSummary>> {
        if let SessionScope::Project { project_id } = scope {
            self.store.get_project(project_id)?;
        }
        let sessions = self.store.list_sessions(Some(scope), include_archived)?;
        if sessions.is_empty() {
            return Ok(Vec::new());
        }

        let ids: Vec<String> = sessions
            .iter()
            .map(|session| session.thread_id.clone())
            .collect();
        let mut metadata_by_id: HashMap<String, ThreadMetadata> = HashMap::new();
        for chunk in ids.chunks(CODEX_LIST_CHUNK_SIZE) {
            let metadata = self.codex.list_thread_metadata(chunk).await?;
            for item in metadata {
                metadata_by_id.insert(item.id.clone(), item);
            }
        }

        let mut changed_missing = false;
        let mut summaries = Vec::with_capacity(sessions.len());
        for mut session in sessions {
            let id = session.thread_id.clone();
            let mut metadata = metadata_by_id.remove(&id);
            let live_summary = live.get(&id);
            let mut missing = false;
            if metadata.is_none() && live_summary.is_none() {
                match self.verify_thread(&id).await {
                    Ok(verified) => {
                        missing = verified.is_none();
                        metadata = verified;
                    }
                    Err(error) => {
                        // Keep the entry openable for retry without hiding the rest of the project.
                        log::warn!("Could not verify thread {id}: {error}");
                    }
                }
            }
            if session.missing != missing {
                self.store.set_session_missing(&id, missing)?;
                session.missing = missing;
                changed_missing = true;
            }
            let summary = match (metadata.as_ref(), live_summary) {
                (None, Some(live)) => live.summary(session),
                (metadata, _) => summary_from_metadata(session, metadata),
            };
            summaries.push(summary);
        }

        if changed_missing {
            self.events.sessions_changed(scope);
        }
        Ok(summaries)
    }

    pub async fn thread_archive(&self, thread_id: &str) -> CoreResult<Session> {
        let sync = self.archive_sync(thread_id);
        let _guard = sync.write.lock().await;
        let session = self.store.visible_session(thread_id)?;
        if session.archived_at.is_none() {
            self.store.set_session_archived(thread_id, Some(now_ms()))?;
        }

        let pending = match self.codex.archive_thread(thread_id).await {
            Ok(()) => false,
            Err(error) => {
                log::warn!("Codex archive failed for {thread_id}; leaving pending retry: {error}");
                true
            }
        };
        self.store.set_archive_pending(thread_id, pending)?;
        self.events.sessions_changed(session.scope());
        self.store.visible_session(thread_id)
    }

    pub async fn thread_unarchive(&self, thread_id: &str) -> CoreResult<Session> {
        let sync = self.archive_sync(thread_id);
        let _guard = sync.write.lock().await;
        let session = self.store.visible_session(thread_id)?;
        if !session.is_archived() && !session.codex_archive_pending {
            return Ok(session);
        }
        if session.is_archived() {
            self.store.set_session_archived(thread_id, None)?;
        }

        let pending = match self.codex.unarchive_thread(thread_id).await {
            Ok(()) => false,
            Err(error) => {
                log::warn!(
                    "Codex unarchive failed for {thread_id}; leaving pending retry: {error}"
                );
                true
            }
        };
        self.store.set_archive_pending(thread_id, pending)?;
        self.events.sessions_changed(session.scope());
        self.store.visible_session(thread_id)
    }

    pub async fn cleanup_missing(&self, thread_id: &str) -> CoreResult<()> {
        let session = self.store.visible_session(thread_id)?;
        if !session.missing || self.verify_thread(thread_id).await?.is_some() {
            self.store.set_session_missing(thread_id, false)?;
            self.events.sessions_changed(session.scope());
            return Err(CoreError::invalid_request("This thread is available again"));
        }
        self.store.delete_session(thread_id)?;
        self.events.sessions_changed(session.scope());
        Ok(())
    }

    pub async fn thread_delete(&self, thread_id: &str) -> CoreResult<()> {
        let session = self.store.visible_session(thread_id)?;
        if session.missing {
            return self.cleanup_missing(thread_id).await;
        }
        match self.codex.delete_thread(thread_id).await {
            Ok(()) => {}
            Err(error) if error.code == codes::SESSION_MISSING => {}
            Err(error) => return Err(error),
        }
        self.store.delete_session(thread_id)?;
        self.events.sessions_changed(session.scope());
        Ok(())
    }

    pub async fn reconcile_archive(&self, thread_id: &str) -> CoreResult<Session> {
        let session = self.store.visible_session(thread_id)?;
        let indexed = self
            .codex
            .list_thread_metadata(&[thread_id.to_string()])
            .await?
            .into_iter()
            .find(|item| item.id == thread_id);
        self.reconcile_session(&session, indexed.as_ref()).await?;
        let session = self.store.visible_session(thread_id)?;
        if session.missing {
            return Err(CoreError::new(
                codes::SESSION_MISSING,
                "Thread no longer exists in Codex",
            ));
        }
        Ok(session)
    }

    async fn reconcile_session(
        &self,
        session: &Session,
        indexed: Option<&ThreadMetadata>,
    ) -> CoreResult<()> {
        let id = &session.thread_id;
        let verified;
        let metadata = if let Some(metadata) = indexed {
            Some(metadata)
        } else {
            verified = self.verify_thread(id).await?;
            verified.as_ref()
        };
        if session.missing != metadata.is_none() {
            self.store.set_session_missing(id, metadata.is_none())?;
            self.events.sessions_changed(session.scope());
        }
        let Some(metadata) = metadata else {
            return Ok(());
        };
        let archived = session.is_archived();
        let needs_write = metadata
            .archived
            .map_or(session.codex_archive_pending, |actual| actual != archived);
        if !needs_write && !session.codex_archive_pending {
            return Ok(());
        }
        let sync = self.archive_sync(id);
        let _guard = sync.write.lock().await;
        // A startup lookup may have begun before a local change or a live
        // archive notification. Never act on its obsolete target.
        let current = self.store.visible_session(id)?;
        if current.archived_at != session.archived_at
            || current.codex_archive_pending != session.codex_archive_pending
        {
            return Ok(());
        }
        let pending = if needs_write {
            let result = if archived {
                self.codex.archive_thread(id).await
            } else {
                self.codex.unarchive_thread(id).await
            };
            sync.corrected.store(true, Ordering::SeqCst);
            if let Err(error) = result {
                log::warn!("Archive convergence failed for {id}, keeping pending retry: {error}");
                true
            } else {
                false
            }
        } else {
            false
        };
        // The live transport can publish a newer archive decision while the
        // correction RPC is in flight. Preserve it and retry the new target.
        let pending = pending || self.store.visible_session(id)?.is_archived() != archived;
        if session.codex_archive_pending != pending {
            self.store.set_archive_pending(id, pending)?;
            self.events.sessions_changed(session.scope());
        }
        Ok(())
    }

    pub async fn reconcile_archives_on_startup(&self) -> Vec<CoreError> {
        let sessions = match self.store.list_sessions(None, true) {
            Ok(sessions) => sessions,
            Err(error) => return vec![error],
        };
        let mut errors = Vec::new();
        for chunk in sessions.chunks(CODEX_LIST_CHUNK_SIZE) {
            let ids: Vec<_> = chunk
                .iter()
                .map(|session| session.thread_id.clone())
                .collect();
            let indexed = match self.codex.list_thread_metadata(&ids).await {
                Ok(items) => items,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            for session in chunk {
                let metadata = indexed.iter().find(|item| item.id == session.thread_id);
                if let Err(error) = self.reconcile_session(session, metadata).await {
                    errors.push(error);
                }
            }
        }
        errors
    }

    pub async fn models_list(&self) -> CoreResult<Vec<ModelInfo>> {
        self.codex.list_models().await
    }

    pub async fn collaboration_modes_list(&self) -> CoreResult<Vec<CollaborationModeInfo>> {
        self.codex.list_collaboration_modes().await
    }

    pub async fn files_search(
        &self,
        target: &ConversationTarget,
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>> {
        let Some(location) = self.store.resolve_target(target)? else {
            return Ok(Vec::new());
        };
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let cwd = location.checked_cwd()?;
        if location.available_roots.is_empty() {
            return Ok(Vec::new());
        }
        self.codex
            .fuzzy_file_search(cwd, &location.available_roots, query)
            .await
    }

    pub fn draft_get(&self, target: &ConversationTarget) -> CoreResult<Option<Draft>> {
        self.store.resolve_target(target)?;
        self.store.get_draft(target)
    }

    pub fn draft_save(&self, target: &ConversationTarget, input: DraftInput) -> CoreResult<Draft> {
        self.store.resolve_target(target)?;
        self.store.save_draft(target, input, now_ms())
    }

    pub fn draft_clear(&self, target: &ConversationTarget) -> CoreResult<()> {
        self.store.resolve_target(target)?;
        self.store.clear_draft(target)
    }

    pub fn settings_get(&self) -> CoreResult<crate::core::model::AppSettings> {
        self.store.get_settings()
    }

    pub fn settings_update(
        &self,
        update: &SettingsUpdate,
    ) -> CoreResult<crate::core::model::AppSettings> {
        let settings = self.store.update_settings(update)?;
        self.emit_catalog(CatalogKind::Settings);
        Ok(settings)
    }
}
