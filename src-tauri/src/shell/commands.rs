use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use uuid::Uuid;

use crate::core::attachments::{MAX_ATTACHMENT_BYTES, check_size};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::history::TimelineHistory;
use crate::core::model::{
    AppInfo, AppSettings, Attachment, CodexDefaults, CodexProbe, CollaborationModeInfo,
    ConversationTarget, DeliveryIntent, Draft, DraftInput, FileSearchResult, ForkPoint, ModelInfo,
    PendingResponse, Project, ProjectAddResult, ProjectSettingsUpdate, QueuedMessage, ReadingState,
    ReferenceSnapshot, SendOutcome, Session, SessionLocation, SessionScope, SessionSummary,
    SettingsUpdate, SidebarChange, SubmissionId, ThreadGoal, ThreadOptions, ThreadOptionsUpdate,
    ThreadSnapshot, UpdateCheckResult,
};
use crate::core::model::{DeliveryReceipt, QueueContext, ReceiptAction, ReceiptOutcome};
use crate::core::search::{FindPage, SearchAction, SearchPage, SearchRequest};

use super::{
    lifecycle::{finish_quit, set_active_thread},
    state::AppState,
};

const MAX_BASE64_CHARS: usize = MAX_ATTACHMENT_BYTES.div_ceil(3) * 4 + 4;

#[tauri::command]
pub fn app_info(app: AppHandle) -> AppInfo {
    AppInfo {
        version: app.package_info().version.to_string(),
        platform: std::env::consts::OS.to_string(),
    }
}

#[tauri::command]
pub async fn codex_probe(state: State<'_, AppState>) -> CoreResult<CodexProbe> {
    state.core.probe().await
}

#[tauri::command]
pub async fn projects_list(state: State<'_, AppState>) -> CoreResult<Vec<Project>> {
    state.core.list_projects().await
}

#[tauri::command]
pub async fn projects_add(
    state: State<'_, AppState>,
    path: String,
    restore_project_id: Option<i64>,
) -> CoreResult<ProjectAddResult> {
    state.core.add_project(&path, restore_project_id).await
}

#[tauri::command]
pub async fn projects_rename(
    state: State<'_, AppState>,
    project_id: i64,
    display_name: String,
) -> CoreResult<Project> {
    state.core.rename_project(project_id, &display_name).await
}

#[tauri::command]
pub async fn projects_remove(state: State<'_, AppState>, project_id: i64) -> CoreResult<()> {
    state.core.remove_project(project_id).await
}

#[tauri::command]
pub async fn projects_update_settings(
    state: State<'_, AppState>,
    update: ProjectSettingsUpdate,
) -> CoreResult<Project> {
    state.core.update_project_settings(update).await
}

#[tauri::command]
pub fn sessions_get(state: State<'_, AppState>, thread_id: String) -> CoreResult<Session> {
    state.core.visible_session(&thread_id)
}

#[tauri::command]
pub fn resolve_target(
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<Option<SessionLocation>> {
    state.core.resolve_target(&target)
}

#[tauri::command]
pub async fn sessions_list(
    state: State<'_, AppState>,
    scope: SessionScope,
    include_archived: bool,
) -> CoreResult<Vec<SessionSummary>> {
    state.core.list_sessions(scope, include_archived).await
}

#[tauri::command]
pub async fn thread_unsent(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<(Vec<Draft>, Vec<QueuedMessage>)> {
    state.core.thread_unsent(&thread_id)
}

#[tauri::command]
pub async fn recover_unsent(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<ConversationTarget> {
    state.core.recover_unsent(&thread_id)
}

#[tauri::command]
pub async fn drafts_list_targets(
    state: State<'_, AppState>,
) -> CoreResult<Vec<ConversationTarget>> {
    state.core.draft_targets()
}

#[tauri::command]
pub async fn reading_save(
    state: State<'_, AppState>,
    thread_id: String,
    reading: ReadingState,
) -> CoreResult<()> {
    state.core.save_reading_state(&thread_id, &reading)
}

#[tauri::command]
pub async fn drafts_hold(
    state: State<'_, AppState>,
    target: ConversationTarget,
    revision: i64,
) -> CoreResult<()> {
    state.core.hold_draft(&target, revision)
}

#[tauri::command]
pub async fn drafts_held(
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<Vec<Draft>> {
    state.core.held_drafts(&target)
}

#[tauri::command]
pub async fn drafts_discard_held(
    state: State<'_, AppState>,
    target: ConversationTarget,
    revision: i64,
) -> CoreResult<()> {
    state.core.discard_held_draft(&target, revision)
}

#[tauri::command]
pub async fn drafts_get(
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<Option<Draft>> {
    state.core.get_draft(&target).await
}

#[tauri::command]
pub async fn drafts_save(
    state: State<'_, AppState>,
    target: ConversationTarget,
    input: DraftInput,
) -> CoreResult<Draft> {
    state.core.save_draft(&target, input).await
}

#[tauri::command]
pub async fn drafts_clear(
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<()> {
    state.core.clear_draft(&target).await
}

#[tauri::command]
pub async fn thread_open(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<ThreadSnapshot> {
    state.core.open_thread(&thread_id).await
}

#[tauri::command]
pub async fn search_conversations(
    state: State<'_, AppState>,
    request: SearchRequest,
) -> CoreResult<SearchPage> {
    let core = state.core.clone();
    tokio::task::spawn_blocking(move || core.search_conversations(&request))
        .await
        .map_err(|_| CoreError::internal("Search interrupted"))?
}

#[tauri::command]
pub async fn search_index(state: State<'_, AppState>, action: SearchAction) -> CoreResult<()> {
    let core = state.core.clone();
    tokio::task::spawn_blocking(move || core.change_search_index(action))
        .await
        .map_err(|_| CoreError::internal("Index operation interrupted"))?
}

#[tauri::command]
pub async fn local_messages(
    state: State<'_, AppState>,
    thread_id: String,
    offset: u32,
) -> CoreResult<Vec<String>> {
    let core = state.core.clone();
    tokio::task::spawn_blocking(move || core.local_messages(&thread_id, offset))
        .await
        .map_err(|_| CoreError::internal("Local read interrupted"))?
}

#[tauri::command]
pub async fn thread_find(
    state: State<'_, AppState>,
    thread_id: String,
    query: String,
    offset: u32,
    include_tools: bool,
) -> CoreResult<FindPage> {
    state
        .core
        .find_matches(&thread_id, &query, offset, include_tools)
        .await
}

#[tauri::command]
pub async fn reference_messages(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<Vec<ReferenceSnapshot>> {
    state.core.reference_messages(&thread_id).await
}

#[tauri::command]
pub fn reference_preview(input: DraftInput) -> CoreResult<String> {
    let message = crate::core::references::compose(input.text.trim(), &input.references)?;
    Ok(crate::core::references::outgoing_text(
        &message,
        &input.attachments,
    ))
}

#[tauri::command]
pub fn reference_links(
    state: State<'_, AppState>,
    thread_id: String,
    client_id: String,
    text: String,
) -> CoreResult<Vec<ReferenceSnapshot>> {
    state.core.reference_links(&thread_id, &client_id, &text)
}

#[tauri::command]
pub async fn thread_history(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<TimelineHistory> {
    Ok(state.core.read_history(&thread_id).await?.into())
}

#[tauri::command]
pub async fn thread_read_archived(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<TimelineHistory> {
    state.core.read_archived_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_start(
    state: State<'_, AppState>,
    target: ConversationTarget,
    input: DraftInput,
    revision: i64,
) -> CoreResult<ThreadSnapshot> {
    state.core.start_draft(&target, input, revision).await
}

#[tauri::command]
pub async fn thread_resync(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<ThreadSnapshot> {
    state.core.resync_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_submit_draft(
    state: State<'_, AppState>,
    thread_id: String,
    revision: i64,
    intent: DeliveryIntent,
) -> CoreResult<SendOutcome> {
    state.core.submit_draft(&thread_id, revision, intent).await
}

#[tauri::command]
pub async fn delivery_receipts(
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<Vec<DeliveryReceipt>> {
    state.core.delivery_receipts(&target)
}

#[tauri::command]
pub async fn delivery_resolve(
    state: State<'_, AppState>,
    client_id: String,
    action: ReceiptAction,
) -> CoreResult<ReceiptOutcome> {
    state.core.resolve_delivery(&client_id, action).await
}

#[tauri::command]
pub async fn thread_queue_pause(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
    state.core.pause_queue(&thread_id).await
}

#[tauri::command]
pub async fn thread_queue_resume(
    state: State<'_, AppState>,
    thread_id: String,
    confirmed: Option<QueueContext>,
) -> CoreResult<()> {
    state.core.resume_queue(&thread_id, confirmed).await
}

#[tauri::command]
pub async fn thread_queue_remove(
    state: State<'_, AppState>,
    thread_id: String,
    item_id: i64,
) -> CoreResult<()> {
    state.core.remove_queue_item(&thread_id, item_id).await
}

#[tauri::command]
pub async fn thread_interrupt(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
    state.core.interrupt_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_set_options(
    state: State<'_, AppState>,
    thread_id: String,
    options: ThreadOptions,
) -> CoreResult<ThreadOptionsUpdate> {
    state.core.set_thread_options(&thread_id, options).await
}

#[tauri::command]
pub async fn thread_rename(
    state: State<'_, AppState>,
    thread_id: String,
    name: String,
) -> CoreResult<()> {
    state.core.rename_thread(&thread_id, &name).await
}

#[tauri::command]
pub fn sidebar_change(state: State<'_, AppState>, change: SidebarChange) -> CoreResult<()> {
    state.core.change_sidebar(&change)
}

#[tauri::command]
pub async fn thread_archive(state: State<'_, AppState>, thread_id: String) -> CoreResult<Session> {
    state.core.archive_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_unarchive(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<Session> {
    state.core.unarchive_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_cleanup_missing(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<()> {
    state.core.cleanup_missing_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_delete(
    state: State<'_, AppState>,
    thread_id: String,
    trash_path: Option<String>,
    only_if_idle: bool,
) -> CoreResult<Option<String>> {
    if only_if_idle {
        state.core.delete_thread_if_idle(&thread_id).await?;
        return Ok(None);
    }
    if let Some(path) = trash_path {
        return state.core.delete_with_trash(&thread_id, &path).await;
    }
    state.core.delete_thread(&thread_id).await?;
    Ok(None)
}

#[tauri::command]
pub async fn trash_candidate(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<Option<String>> {
    state.core.trash_candidate(&thread_id)
}

#[tauri::command]
pub async fn directory_relocate(
    state: State<'_, AppState>,
    target: ConversationTarget,
    path: String,
    submission_id: Option<SubmissionId>,
) -> CoreResult<()> {
    state
        .core
        .relocate_directory(&target, &path, submission_id)
        .await
}

#[tauri::command]
pub async fn thread_fork(
    state: State<'_, AppState>,
    thread_id: String,
    point: Option<ForkPoint>,
) -> CoreResult<ThreadSnapshot> {
    match point {
        Some(point) => state.core.fork_thread_at(&thread_id, point).await,
        None => state.core.fork_thread(&thread_id).await,
    }
}

#[tauri::command]
pub async fn thread_set_goal(
    state: State<'_, AppState>,
    thread_id: String,
    objective: String,
) -> CoreResult<Option<ThreadGoal>> {
    state.core.set_goal(&thread_id, &objective).await
}

#[tauri::command]
pub async fn thread_set_goal_paused(
    state: State<'_, AppState>,
    thread_id: String,
    paused: bool,
) -> CoreResult<()> {
    state.core.set_goal_paused(&thread_id, paused).await
}

#[tauri::command]
pub async fn thread_clear_goal(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
    state.core.clear_goal(&thread_id).await
}

#[tauri::command]
pub async fn subagent_open(
    state: State<'_, AppState>,
    parent_thread_id: String,
    child_thread_id: String,
) -> CoreResult<ThreadSnapshot> {
    state
        .core
        .open_subagent(&parent_thread_id, &child_thread_id)
        .await
}

#[tauri::command]
pub async fn pending_respond(
    state: State<'_, AppState>,
    thread_id: String,
    request_id: String,
    response: PendingResponse,
) -> CoreResult<()> {
    state
        .core
        .respond_pending(&thread_id, &request_id, response)
        .await
}

#[tauri::command]
pub async fn codex_defaults(
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<CodexDefaults> {
    state.core.codex_defaults(&target).await
}

#[tauri::command]
pub async fn models_list(state: State<'_, AppState>) -> CoreResult<Vec<ModelInfo>> {
    state.core.list_models().await
}

#[tauri::command]
pub async fn collaboration_modes_list(
    state: State<'_, AppState>,
) -> CoreResult<Vec<CollaborationModeInfo>> {
    state.core.list_collaboration_modes().await
}

#[tauri::command]
pub async fn composer_inspect(
    state: State<'_, AppState>,
    target: ConversationTarget,
    query: crate::codex::inspection::Inspection,
) -> CoreResult<crate::codex::inspection::InspectionResult> {
    state.core.inspect(&target, query).await
}

#[tauri::command]
pub async fn files_search(
    state: State<'_, AppState>,
    target: ConversationTarget,
    query: String,
) -> CoreResult<Vec<FileSearchResult>> {
    state.core.search_files(&target, &query).await
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> CoreResult<AppSettings> {
    state.core.get_settings().await
}

#[tauri::command]
pub async fn settings_update(
    state: State<'_, AppState>,
    update: SettingsUpdate,
) -> CoreResult<AppSettings> {
    state.core.update_settings(update).await
}

#[tauri::command]
pub async fn attachment_save(
    state: State<'_, AppState>,
    file_name: String,
    bytes_base64: String,
) -> CoreResult<Attachment> {
    if bytes_base64.len() > MAX_BASE64_CHARS {
        return Err(CoreError::new(
            codes::ATTACHMENT_TOO_LARGE,
            "Attachment exceeds the 25 MiB limit",
        ));
    }
    let bytes = STANDARD.decode(bytes_base64.as_bytes()).map_err(|error| {
        CoreError::new(
            codes::ATTACHMENT_INVALID,
            "Attachment data is not valid base64",
        )
        .with_detail(error.to_string())
    })?;
    store_attachment_bytes(&state.app_data_dir, &file_name, bytes).await
}

pub(super) async fn store_attachment_bytes(
    app_data_dir: &Path,
    file_name: &str,
    bytes: Vec<u8>,
) -> CoreResult<Attachment> {
    check_size(bytes.len() as u64)?;
    let id = Uuid::new_v4().to_string();
    let safe_name = sanitize_file_name(file_name);
    let extension = Path::new(&safe_name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("bin")
        .to_string();
    let directory = app_data_dir.join("attachments").join(&id);
    tokio::fs::create_dir_all(&directory).await?;
    let path = directory.join(&safe_name);
    tokio::fs::write(&path, bytes).await?;

    Ok(Attachment {
        id,
        path: path.to_string_lossy().into_owned(),
        name: Some(safe_name),
        mime_type: guess_mime_type(&extension).map(str::to_string),
    })
}

fn sanitize_file_name(file_name: &str) -> String {
    // localImage stores only the path. Keep the portable Unicode basename
    // so that the same display name survives a Codex history round trip.
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let sanitized = super::portable_file_name(base);
    let trimmed = sanitized.trim_matches([' ', '.']);
    if trimmed.is_empty() {
        "attachment.bin".to_string()
    } else {
        let (stem, extension) = trimmed
            .rfind('.')
            .filter(|index| trimmed.len() - index <= 16)
            .map_or((trimmed, ""), |index| trimmed.split_at(index));
        let end = stem.floor_char_boundary(200 - extension.len());
        format!("{}{extension}", &stem[..end])
    }
}

fn guess_mime_type(extension: &str) -> Option<&'static str> {
    match extension.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "pdf" => Some("application/pdf"),
        "txt" | "md" => Some("text/plain"),
        _ => None,
    }
}

#[tauri::command]
pub async fn dialog_pick_directory(app: AppHandle) -> CoreResult<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |path| {
        let _ = tx.send(path);
    });
    let picked = rx
        .await
        .map_err(|_| CoreError::internal("Directory picker closed unexpectedly"))?;
    Ok(picked
        .and_then(|file_path| file_path.into_path().ok())
        .map(path_to_string))
}

#[tauri::command]
pub async fn dialog_pick_image(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CoreResult<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    let picked = rx
        .await
        .map_err(|_| CoreError::internal("Image picker closed unexpectedly"))?;
    let Some(source) = picked.and_then(|file_path| file_path.into_path().ok()) else {
        return Ok(None);
    };
    let metadata = tokio::fs::metadata(&source).await?;
    check_size(metadata.len())?;
    let bytes = tokio::fs::read(&source).await?;
    let file_name = source
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("image")
        .to_string();
    let cached = store_attachment_bytes(&state.app_data_dir, &file_name, bytes).await?;
    Ok(Some(cached.path))
}

fn path_to_string(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

#[tauri::command]
pub async fn shell_open_path(
    app: AppHandle,
    state: State<'_, AppState>,
    target: ConversationTarget,
) -> CoreResult<()> {
    let location = state
        .core
        .resolve_target(&target)?
        .ok_or_else(|| CoreError::new(codes::PROJECT_PATH_INVALID, "No working directory"))?;
    let requested = location.checked_cwd()?;
    app.opener()
        .open_path(requested, None::<&str>)
        .map_err(|error| CoreError::internal("Could not open path").with_detail(error.to_string()))
}

#[tauri::command]
pub fn shell_open_url(app: AppHandle, url: String) -> CoreResult<()> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(CoreError::invalid_request(
            "Only http(s) URLs can be opened externally",
        ));
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| CoreError::internal("Could not open URL").with_detail(error.to_string()))
}

#[tauri::command]
pub async fn updater_check(app: AppHandle) -> CoreResult<UpdateCheckResult> {
    let current_version = app.package_info().version.to_string();
    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(error) => {
            return Ok(UpdateCheckResult {
                configured: false,
                available: false,
                current_version,
                version: None,
                notes: None,
                message: Some(error.to_string()),
            });
        }
    };
    match updater.check().await {
        Ok(Some(update)) => Ok(UpdateCheckResult {
            configured: true,
            available: true,
            current_version,
            version: Some(update.version.clone()),
            notes: update.body.clone(),
            message: None,
        }),
        Ok(None) => Ok(UpdateCheckResult {
            configured: true,
            available: false,
            current_version,
            version: None,
            notes: None,
            message: None,
        }),
        Err(tauri_plugin_updater::Error::EmptyEndpoints) => Ok(UpdateCheckResult {
            configured: false,
            available: false,
            current_version,
            version: None,
            notes: None,
            message: Some("The update endpoint has not been configured".to_string()),
        }),
        Err(error) => Err(
            CoreError::new(codes::UPDATER_UNAVAILABLE, "Update check failed")
                .with_detail(error.to_string()),
        ),
    }
}

#[tauri::command]
pub async fn updater_install(
    app: AppHandle,
    state: State<'_, AppState>,
    confirm_running: bool,
) -> CoreResult<()> {
    if state.quitting.load(Ordering::SeqCst) {
        return Err(CoreError::new(
            codes::UPDATER_UNAVAILABLE,
            "Relay is already shutting down",
        ));
    }
    if !confirm_running && state.core.needs_quit_confirmation().await {
        return Err(CoreError::new(
            codes::UPDATER_CONFIRM_REQUIRED,
            "Running threads must be stopped before installing an update",
        ));
    }
    let updater = app.updater().map_err(|error| {
        CoreError::new(codes::UPDATER_UNAVAILABLE, "Updater is not configured")
            .with_detail(error.to_string())
    })?;
    let update = updater
        .check()
        .await
        .map_err(|error| {
            CoreError::new(codes::UPDATER_UNAVAILABLE, "Update check failed")
                .with_detail(error.to_string())
        })?
        .ok_or_else(|| CoreError::new(codes::UPDATER_UNAVAILABLE, "Relay is already up to date"))?;
    let bytes = update.download(|_, _| {}, || {}).await.map_err(|error| {
        CoreError::new(codes::UPDATER_UNAVAILABLE, "Update download failed")
            .with_detail(error.to_string())
    })?;
    if state.quitting.load(Ordering::SeqCst) {
        return Err(CoreError::new(
            codes::UPDATER_UNAVAILABLE,
            "Relay is already shutting down",
        ));
    }
    if !confirm_running && state.core.needs_quit_confirmation().await {
        return Err(CoreError::new(
            codes::UPDATER_CONFIRM_REQUIRED,
            "Running threads must be stopped before installing an update",
        ));
    }

    if let Err(error) = state.core.shutdown().await {
        log::warn!("RelayCore shutdown reported an error before update install: {error}");
    }
    state.quitting.store(true, Ordering::SeqCst);
    if let Err(error) = update.install(&bytes) {
        state.quitting.store(false, Ordering::SeqCst);
        return Err(
            CoreError::new(codes::UPDATER_UNAVAILABLE, "Update install failed")
                .with_detail(error.to_string()),
        );
    }
    #[cfg(not(target_os = "windows"))]
    app.restart();
    #[cfg(target_os = "windows")]
    Ok(())
}

#[tauri::command]
pub fn app_has_queue(state: State<'_, AppState>) -> bool {
    state.core.has_queued_messages()
}

#[tauri::command]
pub async fn app_restart(
    app: AppHandle,
    state: State<'_, AppState>,
    confirmed: bool,
) -> CoreResult<bool> {
    if !confirmed && state.core.needs_quit_confirmation().await {
        return Ok(false);
    }
    if state.quitting.swap(true, Ordering::SeqCst) {
        return Err(CoreError::invalid_request("Relay is already shutting down"));
    }
    if let Err(error) = state.core.shutdown().await {
        state.quitting.store(false, Ordering::SeqCst);
        return Err(error);
    }
    app.restart()
}

#[tauri::command]
pub async fn app_confirm_quit(
    app: AppHandle,
    state: State<'_, AppState>,
    confirmed: bool,
) -> CoreResult<()> {
    if !confirmed && state.core.needs_quit_confirmation().await {
        super::lifecycle::request_app_quit(&app);
        return Ok(());
    }
    finish_quit(&app, &state).await;
    Ok(())
}

#[tauri::command]
pub fn app_set_active_thread(state: State<'_, AppState>, thread_id: Option<String>) {
    set_active_thread(&state, thread_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_open_path_only_accepts_registered_directories() {
        use crate::store::Store;
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let ProjectAddResult::Added { project } = store
            .add_project(root.path().to_str().unwrap(), Some("Demo"), None, 0)
            .unwrap()
        else {
            panic!("expected a unique project")
        };
        let target = ConversationTarget::project(project.id);
        let mut location = store.resolve_target(&target).unwrap().unwrap();
        assert_eq!(location.checked_cwd().unwrap(), location.cwd);
        assert!(
            store
                .resolve_target(&ConversationTarget::project(project.id + 1))
                .is_err()
        );
        store.remove_project(project.id).unwrap();
        assert!(store.resolve_target(&target).is_err());
        let file = root.path().join("file.txt");
        std::fs::write(&file, "not a directory").unwrap();
        location.cwd = file.to_str().unwrap().to_owned();
        assert_eq!(
            location.checked_cwd().unwrap_err().code,
            codes::PROJECT_PATH_INVALID
        );
    }
}
