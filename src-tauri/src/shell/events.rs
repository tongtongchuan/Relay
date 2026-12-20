use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager};

use tauri_plugin_notification::NotificationExt;
use tokio::sync::broadcast::{Receiver, error::RecvError};

use crate::core::RelayCore;

use crate::core::events::{AppNotification, CatalogKind, CoreEvent, ThreadEvent};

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

/// A lagged bridge must refresh quiet threads too. Keep buffered catalog
/// events and notifications, but skip thread events covered by a snapshot.
pub struct EventBridge {
    core: Arc<RelayCore>,
    receiver: Receiver<CoreEvent>,
    recovered_through: HashMap<String, u64>,
    pending: HashMap<String, HashMap<String, PendingAlert>>,
    replay: VecDeque<AppNotification>,
}

struct PendingAlert {
    created_at: i64,
    delivered: bool,
}

pub enum BridgeUpdate {
    Event(CoreEvent),
    Recovery(Vec<CoreEvent>),
}

impl EventBridge {
    pub fn new(core: Arc<RelayCore>) -> Self {
        Self {
            receiver: core.subscribe_events(),
            core,
            recovered_through: HashMap::new(),
            pending: HashMap::new(),
            replay: VecDeque::new(),
        }
    }

    // Bound deduplication to outstanding requests. A restarted server may
    // reuse a request ID, so also compare the request's creation time.
    fn track_pending(&mut self, thread_id: &str, event: &ThreadEvent) {
        let Some(requests) = event.pending_requests() else {
            return;
        };
        let previous = self.pending.remove(thread_id).unwrap_or_default();
        if requests.is_empty() {
            return;
        }
        let mut current = HashMap::new();
        for request in requests {
            let delivered = previous
                .get(&request.request_id)
                .is_some_and(|old| old.created_at == request.created_at && old.delivered);
            current.insert(
                request.request_id.clone(),
                PendingAlert {
                    created_at: request.created_at,
                    delivered,
                },
            );
        }
        self.pending.insert(thread_id.to_owned(), current);
    }

    fn should_deliver(&mut self, notification: &AppNotification) -> bool {
        let Some(id) = &notification.request_id else {
            return true;
        };
        let Some(alert) = self
            .pending
            .get_mut(&notification.thread_id)
            .and_then(|requests| requests.get_mut(id))
        else {
            // A recovered snapshot has already cleared this buffered request.
            return false;
        };
        !std::mem::replace(&mut alert.delivered, true)
    }

    pub async fn recv(&mut self) -> Option<BridgeUpdate> {
        loop {
            let received = match self.replay.pop_front() {
                Some(notification) => Ok(CoreEvent::Notification { notification }),
                None => self.receiver.recv().await,
            };
            match received {
                Ok(event) => {
                    match &event {
                        CoreEvent::Thread {
                            thread_id,
                            seq,
                            event,
                        } => {
                            if self
                                .recovered_through
                                .get(thread_id)
                                .is_some_and(|last| seq <= last)
                            {
                                continue;
                            }
                            self.recovered_through.remove(thread_id);
                            self.track_pending(thread_id, event);
                        }
                        CoreEvent::Notification { notification }
                            if !self.should_deliver(notification) =>
                        {
                            continue;
                        }
                        _ => {}
                    }
                    return Some(BridgeUpdate::Event(event));
                }
                Err(RecvError::Lagged(skipped)) => {
                    let updates = self.core.recover_thread_events().await;
                    self.recovered_through.clear();
                    for update in &updates {
                        if let CoreEvent::Thread {
                            thread_id,
                            seq,
                            event,
                        } = update
                            && let ThreadEvent::Snapshot { snapshot } = event.as_ref()
                        {
                            self.recovered_through.insert(thread_id.clone(), *seq);
                            self.track_pending(thread_id, event);
                            for request in &snapshot.pending_requests {
                                self.replay.push_back(AppNotification::for_pending(
                                    thread_id,
                                    snapshot.title.as_deref(),
                                    request,
                                ));
                            }
                        }
                    }
                    self.pending
                        .retain(|id, _| self.recovered_through.contains_key(id));
                    log::warn!(
                        "Relay event bridge skipped {skipped} events. Refreshed thread snapshots."
                    );
                    return Some(BridgeUpdate::Recovery(updates));
                }
                Err(RecvError::Closed) => return None,
            }
        }
    }
}

pub fn spawn_event_bridge(app: AppHandle) {
    let state = app.state::<AppState>().inner().clone();
    let mut bridge = EventBridge::new(state.core.clone());

    tauri::async_runtime::spawn(async move {
        while let Some(update) = bridge.recv().await {
            match update {
                BridgeUpdate::Event(event) => {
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
                BridgeUpdate::Recovery(updates) => {
                    let mut counts = HashMap::new();
                    for update in updates {
                        let _ = app.emit(CORE_EVENT, &update);
                        if let CoreEvent::Thread {
                            thread_id, event, ..
                        } = update
                            && let Some(pending) = event.pending_count().filter(|n| *n > 0)
                        {
                            counts.insert(thread_id, pending);
                        }
                    }
                    let total = counts.values().sum();
                    *state.pending_counts.write() = counts;
                    update_tray_badge(&app, total);
                }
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
