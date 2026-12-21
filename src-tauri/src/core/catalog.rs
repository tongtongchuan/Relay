use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::codex::CodexCatalog;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{CatalogKind, CoreEvent, CoreEventSink};
use crate::core::model::{
    Attachment, CollaborationModeInfo, Draft, DraftOptions, FileSearchResult, ModelInfo, Project,
    Session, SessionSummary, SettingsUpdate, ThreadMetadata,
};
use crate::store::Store;

const CODEX_LIST_CHUNK_SIZE: usize = 100;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Canonicalizes a directory for storage and deduplication across platforms.
pub fn normalize_project_path(path: &str) -> CoreResult<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Project directory path is empty",
        ));
    }

    let canonical = std::fs::canonicalize(Path::new(trimmed)).map_err(|error| {
        CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Project directory does not exist",
        )
        .with_detail(error.to_string())
    })?;
    if !canonical.is_dir() {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Project path is not a directory",
        ));
    }

    let normalized = canonical.to_string_lossy().into_owned();
    #[cfg(windows)]
    let normalized = strip_windows_verbatim_prefix(&normalized);
    Ok(normalized)
}

/// Converts Windows verbatim canonical paths back into the ordinary drive or UNC form
/// expected by Codex and by path comparisons elsewhere in Relay.
#[cfg(any(windows, test))]
fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return rest.to_string();
    }
    path.to_string()
}

fn default_project_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn fallback_title(preview: &str) -> String {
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
            let title = metadata
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| fallback_title(&metadata.preview));
            SessionSummary {
                session,
                title,
                preview: metadata.preview.trim().to_string(),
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

/// Coordinates Relay-owned catalog state with the Codex catalog adapter.
pub struct CatalogService {
    store: Arc<Store>,
    codex: Arc<dyn CodexCatalog>,
    events: Arc<dyn CoreEventSink>,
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
        }
    }

    fn emit_catalog(&self, catalog: CatalogKind) {
        self.events.emit(CoreEvent::CatalogChanged { catalog });
    }

    fn require_project(&self, project_id: i64) -> CoreResult<Project> {
        self.store.get_project(project_id)
    }

    fn require_session(&self, thread_id: &str) -> CoreResult<Session> {
        self.store
            .get_session(thread_id)?
            .ok_or_else(|| CoreError::new(codes::SESSION_NOT_FOUND, "Thread was not found"))
    }

    pub fn projects_list(&self) -> CoreResult<Vec<Project>> {
        self.store.list_projects()
    }

    pub fn projects_add(&self, path: &str, display_name: Option<&str>) -> CoreResult<Project> {
        let normalized = normalize_project_path(path)?;
        if self.store.find_project_by_path(&normalized)?.is_some() {
            return Err(CoreError::new(
                codes::PROJECT_ALREADY_EXISTS,
                "This project has already been added",
            ));
        }

        let display_name = display_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| default_project_name(&normalized));

        let project = self
            .store
            .add_project(&normalized, &display_name, now_ms())?;
        self.emit_catalog(CatalogKind::Projects);
        self.events.sessions_changed(project.id);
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

    pub fn projects_remove(&self, project_id: i64) -> CoreResult<()> {
        self.require_project(project_id)?;
        self.store.remove_project(project_id)?;
        self.emit_catalog(CatalogKind::Projects);
        self.events.sessions_changed(project_id);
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
        project_id: i64,
        include_archived: bool,
        live: &HashMap<String, LiveSummary>,
    ) -> CoreResult<Vec<SessionSummary>> {
        self.require_project(project_id)?;
        let sessions = self
            .store
            .list_sessions(Some(project_id), include_archived)?;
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

        summaries.sort_by(|left, right| {
            let left_activity = left.updated_at.unwrap_or_else(|| {
                left.session
                    .last_opened_at
                    .unwrap_or(left.session.created_at)
            });
            let right_activity = right.updated_at.unwrap_or_else(|| {
                right
                    .session
                    .last_opened_at
                    .unwrap_or(right.session.created_at)
            });
            right_activity
                .cmp(&left_activity)
                .then_with(|| left.session.thread_id.cmp(&right.session.thread_id))
        });

        if changed_missing {
            self.events.sessions_changed(project_id);
        }
        Ok(summaries)
    }

    pub async fn thread_archive(&self, thread_id: &str) -> CoreResult<Session> {
        let session = self.require_session(thread_id)?;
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
        self.events.sessions_changed(session.project_id);
        self.require_session(thread_id)
    }

    pub async fn thread_unarchive(&self, thread_id: &str) -> CoreResult<Session> {
        let session = self.require_session(thread_id)?;
        self.store.set_session_archived(thread_id, None)?;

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
        self.events.sessions_changed(session.project_id);
        self.require_session(thread_id)
    }

    pub async fn cleanup_missing(&self, thread_id: &str) -> CoreResult<()> {
        let session = self.require_session(thread_id)?;
        if !session.missing || self.verify_thread(thread_id).await?.is_some() {
            self.store.set_session_missing(thread_id, false)?;
            self.events.sessions_changed(session.project_id);
            return Err(CoreError::invalid_request("This thread is available again"));
        }
        self.store.delete_session(thread_id)?;
        self.events.sessions_changed(session.project_id);
        Ok(())
    }

    pub async fn thread_delete(&self, thread_id: &str) -> CoreResult<()> {
        let session = self.require_session(thread_id)?;
        if session.missing {
            return self.cleanup_missing(thread_id).await;
        }
        match self.codex.delete_thread(thread_id).await {
            Ok(()) => {}
            Err(error) if error.code == codes::SESSION_MISSING => {}
            Err(error) => return Err(error),
        }
        self.store.delete_session(thread_id)?;
        self.events.sessions_changed(session.project_id);
        Ok(())
    }

    pub async fn reconcile_archive(&self, thread_id: &str) -> CoreResult<Session> {
        let session = self.require_session(thread_id)?;
        let indexed = self
            .codex
            .list_thread_metadata(&[thread_id.to_string()])
            .await?
            .into_iter()
            .find(|item| item.id == thread_id);
        self.reconcile_session(&session, indexed.as_ref()).await?;
        let session = self.require_session(thread_id)?;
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
            self.events.sessions_changed(session.project_id);
        }
        let Some(metadata) = metadata else {
            return Ok(());
        };
        let archived = session.is_archived();
        let needs_write = metadata
            .archived
            .map_or(session.codex_archive_pending, |actual| actual != archived);
        let pending = if needs_write {
            let result = if archived {
                self.codex.archive_thread(id).await
            } else {
                self.codex.unarchive_thread(id).await
            };
            if let Err(error) = result {
                log::warn!("Archive convergence failed for {id}, keeping pending retry: {error}");
                true
            } else {
                false
            }
        } else {
            false
        };
        if session.codex_archive_pending != pending {
            self.store.set_archive_pending(id, pending)?;
            self.events.sessions_changed(session.project_id);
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
        project_id: i64,
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>> {
        let project = self.require_project(project_id)?;
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        self.codex.fuzzy_file_search(&project.path, query).await
    }

    pub fn draft_get(&self, project_id: i64) -> CoreResult<Option<Draft>> {
        self.require_project(project_id)?;
        self.store.get_draft(project_id)
    }

    pub fn draft_save(
        &self,
        project_id: i64,
        text: &str,
        attachments: &[Attachment],
        options: Option<DraftOptions>,
    ) -> CoreResult<Draft> {
        self.require_project(project_id)?;
        self.store
            .save_draft(project_id, text, attachments, options, now_ms())
    }

    pub fn draft_clear(&self, project_id: i64) -> CoreResult<()> {
        self.require_project(project_id)?;
        self.store.clear_draft(project_id)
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

#[cfg(test)]
mod tests {
    use super::strip_windows_verbatim_prefix;

    #[test]
    fn strips_windows_verbatim_drive_and_unc_prefixes() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\work\relay"),
            r"C:\work\relay"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\relay"),
            r"\\server\share\relay"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"C:\work\relay"),
            r"C:\work\relay"
        );
    }
}
