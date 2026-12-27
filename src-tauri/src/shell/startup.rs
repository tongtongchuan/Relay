use std::path::PathBuf;

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

use super::{i18n, lifecycle};
use crate::core::{RelayCore, errors::CoreError};
use crate::store::home::Selection;

/// Settings and the WebView normally depend on an open catalog. Keep recovery
/// independent of both, and never block the event loop on a native dialog.
pub(crate) fn recover(app: AppHandle, data: PathBuf, mut error: CoreError) {
    if let Some(window) = app.get_webview_window(lifecycle::MAIN_WINDOW) {
        let _ = window.hide();
    }
    tauri::async_runtime::spawn_blocking(move || {
        let language = i18n::system_language();
        let (choose, reset, quit) = match language {
            i18n::ShellLanguage::ZhCn => ("选择文件夹", "恢复默认", "退出"),
            i18n::ShellLanguage::En => ("Choose folder", "Restore default", "Quit"),
        };
        loop {
            let diagnostic = i18n::catalog_open_error(language, &data, &error);
            log::error!("{diagnostic}");
            let result = app
                .dialog()
                .message(diagnostic)
                .title("Relay")
                .kind(MessageDialogKind::Error)
                .buttons(MessageDialogButtons::YesNoCancelCustom(
                    choose.into(),
                    reset.into(),
                    quit.into(),
                ))
                .blocking_show_with_result();
            let selection = match result {
                MessageDialogResult::Custom(label) if label == choose => {
                    let Some(path) = app
                        .dialog()
                        .file()
                        .blocking_pick_folder()
                        .and_then(|path| path.into_path().ok())
                    else {
                        continue;
                    };
                    Selection::Choose(path)
                }
                MessageDialogResult::Custom(label) if label == reset => Selection::Reset,
                _ => {
                    app.exit(1);
                    return;
                }
            };
            match RelayCore::open_desktop(&data, selection) {
                Ok(core) => {
                    let handle = app.clone();
                    if let Err(err) = app.run_on_main_thread(move || {
                        if let Err(err) = crate::start_services(&handle, core, data) {
                            log::error!("Could not start Relay: {err}");
                            handle.exit(1);
                            return;
                        }
                        // Replace any failed startup queries from the hidden WebView.
                        if let Some(window) = handle.get_webview_window(lifecycle::MAIN_WINDOW) {
                            let _ = window.reload();
                        }
                        lifecycle::show_main_window(&handle);
                    }) {
                        log::error!("Could not finish recovery: {err}");
                        app.exit(1);
                    }
                    return;
                }
                Err(err) => error = err,
            }
        }
    });
}
