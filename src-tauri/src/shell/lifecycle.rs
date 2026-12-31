use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::state::AppState;

pub const MAIN_WINDOW: &str = "main";
pub const QUIT_REQUESTED_EVENT: &str = "app://quit-requested";

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn install_close_handler<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let state = app.state::<AppState>().inner().clone();
    let window_handle = window.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event
            && !state.quitting.load(Ordering::SeqCst)
        {
            api.prevent_close();
            let _ = window_handle.emit("app://hiding", ());
            let _ = window_handle.hide();
        }
    });
}

/// Called by the tray menu and window close paths when the user wants to quit.
pub fn request_app_quit<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>().inner().clone();
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let running = state.core.needs_quit_confirmation().await;
        if running {
            show_main_window(&app_handle);
        }
        // The webview must flush debounced drafts before even an idle exit.
        let _ = app_handle.emit(QUIT_REQUESTED_EVENT, running);
    });
}

pub async fn finish_quit<R: Runtime>(app: &AppHandle<R>, state: &AppState) {
    if state.quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Err(error) = state.core.shutdown().await {
        log::warn!("RelayCore shutdown reported an error: {error}");
    }
    app.exit(0);
}

pub fn active_thread(state: &AppState) -> Option<String> {
    state.active_thread.read().clone()
}

pub fn set_active_thread(state: &AppState, thread_id: Option<String>) {
    *state.active_thread.write() = thread_id;
}
