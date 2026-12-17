#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod codex;

use codex::{Codex, Problem, Status};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, RunEvent, State, ipc::Channel};

fn codex_package(app: &AppHandle) -> Result<PathBuf, Problem> {
    let resources = app.path().resource_dir().map_err(|_| Problem::Missing)?;

    // linuxdeploy patches every ELF below usr/lib, invalidating the digest of
    // Codex's bundled bwrap. Both Linux formats keep the package in usr/libexec.
    #[cfg(target_os = "linux")]
    {
        if cfg!(dev) {
            return Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/codex"));
        }
        let prefix = resources.ancestors().nth(2).ok_or(Problem::Missing)?;
        Ok(prefix.join("libexec/relay/codex"))
    }
    #[cfg(not(target_os = "linux"))]
    Ok(resources.join("resources/codex"))
}

#[tauri::command]
async fn connect(
    app: AppHandle,
    codex: State<'_, Codex>,
    updates: Channel<Status>,
) -> Result<(), Problem> {
    let package = codex_package(&app)?;
    let home = app
        .path()
        .app_local_data_dir()
        .map_err(|_| Problem::Storage)?
        .join("codex");
    codex
        .connect(&package, &home, move |status| {
            let _ = updates.send(status);
        })
        .await
}

fn main() {
    tauri::Builder::default()
        .manage(Codex::default())
        .invoke_handler(tauri::generate_handler![connect])
        .build(tauri::generate_context!())
        .expect("could not start Relay")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                tauri::async_runtime::block_on(app.state::<Codex>().shutdown());
            }
        });
}
