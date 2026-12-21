use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::UpdaterExt;
use uuid::Uuid;

use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{
    AppInfo, AppSettings, Attachment, CodexDefaults, CodexProbe, CollaborationModeInfo, Draft,
    DraftOptions, FileSearchResult, ModelInfo, PendingResponse, Project, QueuedMessage,
    SendOutcome, SessionSummary, SettingsUpdate, ThreadGoal, ThreadOptions, ThreadOptionsUpdate,
    ThreadSnapshot, TimelineItem, UpdateCheckResult,
};

use super::{
    lifecycle::{finish_quit, set_active_thread},
    state::AppState,
};

const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;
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
pub async fn projects_add(state: State<'_, AppState>, path: String) -> CoreResult<Project> {
    state.core.add_project(&path).await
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
pub async fn sessions_list(
    state: State<'_, AppState>,
    project_id: i64,
    include_archived: bool,
) -> CoreResult<Vec<SessionSummary>> {
    state.core.list_sessions(project_id, include_archived).await
}

#[tauri::command]
pub async fn drafts_get(state: State<'_, AppState>, project_id: i64) -> CoreResult<Option<Draft>> {
    state.core.get_draft(project_id).await
}

#[tauri::command]
pub async fn drafts_save(
    state: State<'_, AppState>,
    project_id: i64,
    text: String,
    attachments: Vec<Attachment>,
    draft_options: Option<DraftOptions>,
) -> CoreResult<Draft> {
    state
        .core
        .save_draft(project_id, &text, &attachments, draft_options)
        .await
}

#[tauri::command]
pub async fn drafts_clear(state: State<'_, AppState>, project_id: i64) -> CoreResult<()> {
    state.core.clear_draft(project_id).await
}

#[tauri::command]
pub async fn thread_open(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<ThreadSnapshot> {
    state.core.open_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_read_archived(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<Vec<TimelineItem>> {
    state.core.read_archived_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_start(
    state: State<'_, AppState>,
    project_id: i64,
    text: String,
    attachments: Vec<Attachment>,
    draft_options: Option<DraftOptions>,
) -> CoreResult<ThreadSnapshot> {
    state
        .core
        .start_thread_with_options(
            project_id,
            &text,
            &attachments,
            draft_options.unwrap_or_default(),
        )
        .await
}

#[tauri::command]
pub async fn thread_resync(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<ThreadSnapshot> {
    state.core.resync_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_send(
    state: State<'_, AppState>,
    thread_id: String,
    text: String,
    attachments: Vec<Attachment>,
) -> CoreResult<SendOutcome> {
    state
        .core
        .send_message(&thread_id, &text, &attachments)
        .await
}

#[tauri::command]
pub async fn thread_steer(
    state: State<'_, AppState>,
    thread_id: String,
    text: String,
    attachments: Vec<Attachment>,
    expected_turn_id: String,
) -> CoreResult<()> {
    state
        .core
        .steer_message(&thread_id, &text, &attachments, &expected_turn_id)
        .await
}

#[tauri::command]
pub async fn thread_queue_add(
    state: State<'_, AppState>,
    thread_id: String,
    text: String,
    attachments: Vec<Attachment>,
    expected_turn_id: String,
) -> CoreResult<QueuedMessage> {
    state
        .core
        .queue_message(&thread_id, &text, &attachments, &expected_turn_id)
        .await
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
pub async fn thread_archive(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
    state.core.archive_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_unarchive(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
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
pub async fn thread_delete(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
    state.core.delete_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_fork(
    state: State<'_, AppState>,
    thread_id: String,
) -> CoreResult<ThreadSnapshot> {
    state.core.fork_thread(&thread_id).await
}

#[tauri::command]
pub async fn thread_compact(state: State<'_, AppState>, thread_id: String) -> CoreResult<()> {
    state.core.compact_thread(&thread_id).await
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
    project_id: i64,
) -> CoreResult<CodexDefaults> {
    state.core.codex_defaults(project_id).await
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
pub async fn files_search(
    state: State<'_, AppState>,
    project_id: i64,
    query: String,
) -> CoreResult<Vec<FileSearchResult>> {
    state.core.search_files(project_id, &query).await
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
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(CoreError::new(
            codes::ATTACHMENT_TOO_LARGE,
            "Attachment exceeds the 25 MiB limit",
        ));
    }

    store_attachment_bytes(&state.app_data_dir, &file_name, bytes).await
}

async fn store_attachment_bytes(
    app_data_dir: &Path,
    file_name: &str,
    bytes: Vec<u8>,
) -> CoreResult<Attachment> {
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
        name: Some(file_name.to_string()),
        mime_type: guess_mime_type(&extension).map(str::to_string),
    })
}

fn sanitize_file_name(file_name: &str) -> String {
    let base = Path::new(file_name)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("attachment.bin");
    let sanitized: String = base
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_' | ' ') {
                ch
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    let trimmed = sanitized.trim().trim_matches('.');
    if trimmed.is_empty() {
        "attachment.bin".to_string()
    } else {
        trimmed.to_string()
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
    if metadata.len() > MAX_ATTACHMENT_BYTES as u64 {
        return Err(CoreError::new(
            codes::ATTACHMENT_TOO_LARGE,
            "Attachment exceeds the 25 MiB limit",
        ));
    }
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
    path: String,
) -> CoreResult<()> {
    let projects = state.core.list_projects().await?;
    let requested = resolve_registered_project_directory(&path, &projects).await?;
    app.opener()
        .open_path(requested.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|error| CoreError::internal("Could not open path").with_detail(error.to_string()))
}

async fn resolve_registered_project_directory(
    path: &str,
    projects: &[Project],
) -> CoreResult<PathBuf> {
    let requested = tokio::fs::canonicalize(path).await.map_err(|error| {
        CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "The requested path does not exist",
        )
        .with_detail(error.to_string())
    })?;
    let metadata = tokio::fs::metadata(&requested).await.map_err(|error| {
        CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "The requested path is not accessible",
        )
        .with_detail(error.to_string())
    })?;
    if !metadata.is_dir() {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "The requested path is not a directory",
        ));
    }
    let mut registered = false;
    for project in projects {
        if let Ok(candidate) = tokio::fs::canonicalize(&project.path).await
            && candidate == requested
        {
            registered = true;
            break;
        }
    }
    if !registered {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "The requested directory is not an added Relay project",
        ));
    }
    Ok(requested)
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
    if !confirm_running && state.core.has_running_threads().await {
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
    if !confirm_running && state.core.has_running_threads().await {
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
pub async fn app_confirm_quit(app: AppHandle, state: State<'_, AppState>) -> CoreResult<()> {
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

    fn project(path: &Path) -> Project {
        Project {
            id: 1,
            path: path.to_string_lossy().into_owned(),
            display_name: "Demo".to_string(),
            added_at: 0,
        }
    }

    #[tokio::test]
    async fn shell_open_path_only_accepts_registered_directories() {
        let root = tempfile::tempdir().expect("temp dir");
        let project_dir = root.path().join("project");
        let outside_dir = root.path().join("outside");
        let file = root.path().join("file.txt");
        std::fs::create_dir_all(&project_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(&file, "not a project").unwrap();
        let projects = vec![project(&project_dir)];

        assert!(
            resolve_registered_project_directory(project_dir.to_str().unwrap(), &projects)
                .await
                .is_ok()
        );
        let outside =
            resolve_registered_project_directory(outside_dir.to_str().unwrap(), &projects)
                .await
                .unwrap_err();
        assert_eq!(outside.code, codes::PROJECT_PATH_INVALID);
        let not_directory = resolve_registered_project_directory(file.to_str().unwrap(), &projects)
            .await
            .unwrap_err();
        assert_eq!(not_directory.code, codes::PROJECT_PATH_INVALID);
    }
}
