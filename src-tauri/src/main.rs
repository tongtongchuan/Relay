#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod codex;

use codex::{Codex, ConnectionError, LaunchPaths, Status};
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, RunEvent, ipc::Channel};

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
    Ok(LaunchPaths { package, home })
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn installed_codex_stays_under_the_bundle_prefix() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.linux.conf.json")).unwrap();
        for root in [Path::new("/"), Path::new("/tmp/Relay 测试")] {
            let resources = root.join("usr/lib/Relay");
            let path = codex_package_in(&resources, false).unwrap();
            let destination = Path::new("/").join(path.strip_prefix(root).unwrap());
            for format in ["deb", "appimage"] {
                assert_eq!(
                    config["bundle"]["linux"][format]["files"][destination.to_str().unwrap()],
                    "resources/codex"
                );
            }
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
