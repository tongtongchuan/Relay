#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod attachments;

use relay::{
    SendInput,
    codex::{
        Codex, ConnectionError, Event, Failure, HistoryPage, LaunchPaths, Status, ThreadPage,
        TurnSummary,
    },
    profile::{self, ChatIndex, Problem, Profile, ProviderInput, Settings},
};
#[cfg(target_os = "linux")]
use std::path::Path;
use std::{path::PathBuf, process::ExitCode};
use tauri::{AppHandle, Manager, RunEvent, ipc::Channel};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

#[cfg(target_os = "linux")]
fn codex_package_in(resources: &Path, dev: bool) -> Result<PathBuf, ConnectionError> {
    if dev {
        return Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/codex"));
    }
    // Tauri resolves <bundle>/usr/lib/<product> in both .deb and AppImage.
    // Keep the bundle prefix even when running from a relocated extraction.
    let usr = resources
        .parent()
        .filter(|lib| lib.ends_with("usr/lib"))
        .and_then(Path::parent)
        .ok_or(ConnectionError::Missing)?;
    Ok(usr.join(env!("RELAY_CODEX_DIR")))
}

fn data_dir(app: &AppHandle) -> tauri::Result<PathBuf> {
    app.path().app_local_data_dir()
}

fn launch_paths(app: &AppHandle) -> Result<LaunchPaths, ConnectionError> {
    let resources = app
        .path()
        .resource_dir()
        .map_err(|_| ConnectionError::Missing)?;
    #[cfg(target_os = "linux")]
    let package = codex_package_in(&resources, cfg!(dev))?;
    #[cfg(not(target_os = "linux"))]
    let package = resources.join("resources/codex");
    let home = data_dir(app)
        .map_err(|_| ConnectionError::CodexStorage)?
        .join("codex");
    let executable = std::env::current_exe().map_err(|_| ConnectionError::Launch)?;
    Ok(LaunchPaths {
        package,
        home,
        executable,
    })
}

#[tauri::command]
async fn connect(app: AppHandle, updates: Channel<Status>) {
    let codex = app.state::<Codex>();
    let report = move |status| {
        let _ = updates.send(status);
    };
    match launch_paths(&app) {
        Ok(paths) => codex.connect(paths, report).await,
        Err(reason) => {
            codex.shutdown().await;
            report(Status::Failed { reason });
        }
    }
}

fn profile_for(app: &AppHandle) -> Result<Profile, Problem> {
    let root = data_dir(app).map_err(|_| Problem::Storage)?;
    Profile::open(root.join("profile"))
}

#[tauri::command]
async fn settings(app: AppHandle) -> Result<Settings, Problem> {
    Ok(profile_for(&app)?.settings())
}

#[tauri::command]
async fn pick_workspace(window: tauri::WebviewWindow) -> Result<Option<Settings>, Problem> {
    let Some(folder) = window
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_folder()
    else {
        return Ok(None);
    };
    let path = folder.into_path().map_err(|_| Problem::MissingWorkspace)?;
    profile_for(window.app_handle())?
        .add_workspace(&path)
        .map(Some)
}

#[tauri::command]
async fn select_workspace(app: AppHandle, id: Uuid) -> Result<Settings, Problem> {
    profile_for(&app)?.select_workspace(id)
}

#[tauri::command]
async fn save_provider(app: AppHandle, input: ProviderInput) -> Result<Settings, Problem> {
    profile_for(&app)?.save_provider(input)
}

#[tauri::command]
async fn remove_provider(app: AppHandle, id: Uuid) -> Result<Settings, Problem> {
    profile_for(&app)?.remove_provider(id)
}

#[tauri::command]
async fn default_provider(app: AppHandle, id: Uuid) -> Result<Settings, Problem> {
    profile_for(&app)?.default_provider(id)
}

#[tauri::command]
async fn load_chats(app: AppHandle) -> Result<ChatIndex, Problem> {
    profile_for(&app)?.chats()
}

#[tauri::command]
async fn save_chats(app: AppHandle, index: ChatIndex) -> Result<(), Problem> {
    profile_for(&app)?.save_chats(index)
}

#[tauri::command]
async fn list_threads(app: AppHandle, cursor: Option<String>) -> Result<ThreadPage, Failure> {
    app.state::<Codex>().threads(cursor).await
}

#[tauri::command]
async fn latest_turn(app: AppHandle, thread_id: String) -> Result<Option<TurnSummary>, Failure> {
    app.state::<Codex>().latest_turn(&thread_id).await
}

#[tauri::command]
async fn history(
    app: AppHandle,
    thread_id: String,
    cursor: Option<String>,
) -> Result<HistoryPage, Failure> {
    let mut page = app.state::<Codex>().history(&thread_id, cursor, 20).await?;
    if page.turns.iter().all(|turn| turn.images.is_empty()) {
        return Ok(page);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let profile = profile_for(&app).map_err(Failure::Profile)?;
        page.cache_images(&profile);
        Ok(page)
    })
    .await
    .map_err(|_| Failure::Offline)?
}

#[tauri::command]
async fn stop_turn(app: AppHandle, attempt: u64) -> Result<(), Failure> {
    app.state::<Codex>().stop(attempt).await
}

#[tauri::command]
async fn decide(app: AppHandle, attempt: u64, token: Uuid, allow: bool) -> Result<(), Failure> {
    app.state::<Codex>().decide(attempt, token, allow).await
}

#[tauri::command]
async fn image_support(
    app: AppHandle,
) -> Result<std::collections::BTreeMap<String, bool>, Failure> {
    app.state::<Codex>().image_support().await
}

#[tauri::command]
async fn store_image(app: AppHandle, url: String) -> Result<Uuid, Problem> {
    tauri::async_runtime::spawn_blocking(move || profile_for(&app)?.store_image(&url))
        .await
        .map_err(|_| Problem::Storage)?
}

#[tauri::command]
async fn preview_image(app: AppHandle, id: Uuid) -> Result<String, Problem> {
    profile_for(&app)?.image(id)
}

fn web_address(address: &str) -> Result<url::Url, ()> {
    let url = url::Url::parse(address).map_err(|_| ())?;
    if matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
    {
        Ok(url)
    } else {
        Err(())
    }
}

#[tauri::command]
async fn open_link(address: String) -> Result<(), ()> {
    let url = web_address(&address)?;
    open::that_detached(url.as_str()).map_err(|_| ())
}

#[tauri::command]
async fn send_message(app: AppHandle, input: SendInput, updates: Channel<Event>) {
    let codex = app.state::<Codex>();
    relay::send_message(&codex, profile_for(&app), input, move |event| {
        let _ = updates.send(event);
    })
    .await;
}

fn main() -> ExitCode {
    if let Some(code) = profile::run_token_mode() {
        return code;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(attachments::DropSlot::default())
        .on_window_event(attachments::on_window_event)
        .manage(Codex::default())
        .invoke_handler(tauri::generate_handler![
            connect,
            settings,
            pick_workspace,
            select_workspace,
            save_provider,
            remove_provider,
            default_provider,
            load_chats,
            save_chats,
            list_threads,
            latest_turn,
            history,
            stop_turn,
            decide,
            attachments::dropped_images,
            attachments::paste_image,
            attachments::copy_text,
            store_image,
            preview_image,
            image_support,
            open_link,
            send_message
        ])
        .build(tauri::generate_context!())
        .expect("could not start Relay")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<Codex>().shutdown());
            }
        });
    ExitCode::SUCCESS
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn installed_codex_stays_under_the_bundle_prefix() {
        for root in [Path::new("/"), Path::new("/tmp/Relay 测试")] {
            let resources = root.join("usr/lib/Relay");
            let path = codex_package_in(&resources, false).unwrap();
            assert_eq!(path, root.join("usr").join(env!("RELAY_CODEX_DIR")));
        }
    }

    #[test]
    fn only_dev_uses_the_source_tree() {
        let resources = Path::new("/tmp/target/debug");
        assert_eq!(
            codex_package_in(resources, true).unwrap(),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/codex")
        );
        assert_eq!(
            codex_package_in(resources, false),
            Err(ConnectionError::Missing)
        );
    }
}
