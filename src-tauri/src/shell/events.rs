use tauri::{AppHandle, Emitter, Manager};

use tauri_plugin_notification::NotificationExt;

use crate::core::events::{CatalogKind, CoreEvent};

use super::{
    i18n::{self, ShellLanguage},
    lifecycle::{active_thread, show_main_window},
    state::AppState,
    tray::{set_tray_language, update_tray_badge},
};

pub const CORE_EVENT: &str = "core://event";
pub const OPEN_THREAD_EVENT: &str = "app://open-thread";

pub fn register_notification_actions(app: &AppHandle) {
    let app_handle = app.clone();
    if let Err(error) = app.notification().on_action(move |action| {
        if action.action_id() != "tap" {
            return;
        }
        let Some(thread_id) = action
            .notification()
            .and_then(|notification| notification.extra().get("threadId"))
            .and_then(|value| value.as_str())
            .map(str::to_string)
        else {
            return;
        };
        show_main_window(&app_handle);
        let _ = app_handle.emit(
            OPEN_THREAD_EVENT,
            serde_json::json!({ "threadId": thread_id }),
        );
    }) {
        log::warn!("Could not register notification click handler: {error}");
    }
}

pub fn spawn_event_bridge(app: AppHandle) {
    let state = app.state::<AppState>().inner().clone();
    let mut receiver = state.core.subscribe_events();

    tauri::async_runtime::spawn(async move {
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    let _ = app.emit(CORE_EVENT, &event);
                    match &event {
                        CoreEvent::Thread {
                            thread_id, event, ..
                        } => {
                            let Some(pending) = event.pending_count() else {
                                continue;
                            };
                            let mut counts = state.pending_counts.write();
                            if pending == 0 {
                                counts.remove(thread_id);
                            } else {
                                counts.insert(thread_id.clone(), pending);
                            }
                            let total: usize = counts.values().sum();
                            drop(counts);
                            update_tray_badge(&app, total);
                        }
                        CoreEvent::Notification { notification } => {
                            let language = state
                                .core
                                .get_settings()
                                .await
                                .map(|settings| i18n::resolve(settings.language))
                                .unwrap_or_else(|_| *state.language.read());
                            maybe_show_notification(&app, &state, notification, language);
                        }
                        CoreEvent::CatalogChanged {
                            catalog: CatalogKind::Settings,
                        } => {
                            if let Ok(settings) = state.core.get_settings().await {
                                set_tray_language(&app, &state, settings.language);
                            }
                        }
                        _ => {}
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    let counts = state.core.pending_counts().await;
                    let total = counts.values().sum();
                    *state.pending_counts.write() = counts;
                    update_tray_badge(&app, total);
                    log::warn!(
                        "Relay event bridge lagged by {skipped} events; clients will resync"
                    );
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn maybe_show_notification(
    app: &AppHandle,
    state: &AppState,
    notification: &crate::core::events::AppNotification,
    language: ShellLanguage,
) {
    let focused = app
        .get_webview_window(super::lifecycle::MAIN_WINDOW)
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false);
    let viewing_same_thread =
        focused && active_thread(state).as_deref() == Some(notification.thread_id.as_str());

    if viewing_same_thread {
        return;
    }

    let (title, body) = i18n::notification_copy(language, notification);
    let result = app
        .notification()
        .builder()
        .title(&title)
        .body(&body)
        .extra("threadId", notification.thread_id.clone())
        .show();
    if let Err(error) = result {
        log::warn!("Could not show OS notification: {error}");
    }
}
