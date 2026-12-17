#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use relay::{
    codex::{Codex, ConnectionError, Event, Failure, LaunchPaths, Status},
    profile::{self, Problem, Profile, Provider, ProviderInput, Settings, Workspace},
};
use serde::Deserialize;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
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

fn launch_paths(app: &AppHandle) -> Result<LaunchPaths, ConnectionError> {
    let resources = app
        .path()
        .resource_dir()
        .map_err(|_| ConnectionError::Missing)?;
    #[cfg(target_os = "linux")]
    let package = codex_package_in(&resources, cfg!(dev))?;
    #[cfg(not(target_os = "linux"))]
    let package = resources.join("resources/codex");
    let home = app
        .path()
        .app_local_data_dir()
        .map_err(|_| ConnectionError::Storage)?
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
    let root = app
        .path()
        .app_local_data_dir()
        .map_err(|_| Problem::Storage)?;
    Profile::open(root.join("profile"))
}

#[tauri::command]
async fn settings(app: AppHandle) -> Result<Settings, Problem> {
    Ok(profile_for(&app)?.settings())
}

#[tauri::command]
async fn pick_workspace(window: tauri::WebviewWindow) -> Result<Option<Workspace>, Problem> {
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
async fn save_provider(app: AppHandle, input: ProviderInput) -> Result<Provider, Problem> {
    profile_for(&app)?.save_provider(input)
}

#[tauri::command]
async fn remove_provider(app: AppHandle, id: Uuid) -> Result<(), Problem> {
    profile_for(&app)?.remove_provider(id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendInput {
    workspace_id: Uuid,
    provider_id: Uuid,
    model: String,
    thread_id: Option<String>,
    text: String,
}

#[tauri::command]
async fn send_text(app: AppHandle, input: SendInput, updates: Channel<Event>) {
    let target = profile_for(&app)
        .and_then(|profile| profile.target(input.workspace_id, input.provider_id, input.model));
    let report = move |event| {
        let _ = updates.send(event);
    };
    match target {
        Ok(target) => {
            app.state::<Codex>()
                .send(target, input.thread_id, input.text, report)
                .await
        }
        Err(error) => report(Event::Failed {
            reason: Failure::Profile(error),
        }),
    }
}

fn main() {
    // Codex runs this mode with the profile as its working directory and
    // captures stdout through a pipe. Never start a WebView in token mode.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--relay-provider-token"))
    {
        use std::io::IsTerminal;
        let mut stdout = std::io::stdout().lock();
        let id = std::env::args_os()
            .nth(2)
            .and_then(|s| s.to_str()?.parse::<Uuid>().ok());
        if !stdout.is_terminal()
            && let Some(id) = id
            && let Ok(root) = std::env::current_dir()
            && profile::write_token(&root, id, &mut stdout).is_ok()
        {
            return;
        }
        std::process::exit(1);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Codex::default())
        .invoke_handler(tauri::generate_handler![
            connect,
            settings,
            pick_workspace,
            save_provider,
            remove_provider,
            send_text
        ])
        .build(tauri::generate_context!())
        .expect("could not start Relay")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<Codex>().shutdown());
            }
        });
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
