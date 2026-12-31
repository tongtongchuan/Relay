use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager};

use tauri_plugin_notification::NotificationExt;
use tokio::sync::broadcast::{Receiver, error::RecvError};

use crate::core::RelayCore;

use crate::core::events::{AppNotification, CatalogKind, CoreEvent, NotificationKind, ThreadEvent};
use crate::core::model::AppSettings;

use super::{
    i18n,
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
                                self.replay.extend(AppNotification::for_pending(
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
                            // On a settings or catalog read error, keep the in-app
                            // event but never send potentially private content to the OS.
                            if let Ok(settings) = state.core.get_settings().await
                                && let Ok(session) =
                                    state.core.visible_session(&notification.thread_id)
                            {
                                maybe_show_notification(
                                    &app,
                                    &state,
                                    notification,
                                    &settings,
                                    session.project_id,
                                );
                            }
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
    notification: &AppNotification,
    settings: &AppSettings,
    project_id: Option<i64>,
) {
    let focused = app
        .get_webview_window(super::lifecycle::MAIN_WINDOW)
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false);
    let viewing_same_thread =
        focused && active_thread(state).as_deref() == Some(notification.thread_id.as_str());

    let Some((title, body)) =
        system_notification(notification, settings, project_id, viewing_same_thread)
    else {
        return;
    };
    let mut builder = app.notification().builder().title(&title);
    if let Some(body) = body {
        builder = builder.body(&body);
    }
    let result = builder
        .extra("threadId", notification.thread_id.clone())
        .show();
    if let Err(error) = result {
        log::warn!("Could not show OS notification: {error}");
    }
}

fn system_notification(
    notification: &AppNotification,
    settings: &AppSettings,
    project_id: Option<i64>,
    viewing_same_thread: bool,
) -> Option<(String, Option<String>)> {
    if viewing_same_thread || project_id.is_some_and(|id| settings.muted_project_ids.contains(&id))
    {
        return None;
    }
    let prefs = &settings.notifications;
    let enabled = match notification.kind {
        NotificationKind::Approval => prefs.approval,
        NotificationKind::UserInput => prefs.user_input,
        NotificationKind::TurnCompleted => prefs.turn_completed,
        NotificationKind::QueueCompleted => prefs.queue_completed,
        NotificationKind::GoalCompleted => prefs.goal_completed,
        NotificationKind::TurnFailed => prefs.turn_failed,
    };
    if !enabled {
        return None;
    }
    let language = i18n::resolve(settings.language);
    // Session titles can contain the user's first prompt.
    if prefs.hide_content {
        return Some((
            i18n::notification_status(language, notification.kind).into(),
            None,
        ));
    }
    let (title, body) = i18n::notification_copy(language, notification);
    Some((title, Some(body)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::Language;

    #[test]
    fn system_notification_respects_focus_categories_project_and_private_content() {
        let mut settings = AppSettings {
            language: Language::ZhCn,
            muted_project_ids: vec![7],
            ..Default::default()
        };
        let mut notification = AppNotification {
            kind: NotificationKind::Approval,
            thread_id: "t".into(),
            title: "private title".into(),
            body: "private command".into(),
            request_id: Some("req".into()),
        };
        assert!(system_notification(&notification, &settings, Some(7), false).is_none());
        assert!(system_notification(&notification, &settings, Some(8), true).is_none());
        assert_eq!(
            system_notification(&notification, &settings, None, false),
            Some(("private title".into(), Some("private command".into())))
        );
        settings.notifications.hide_content = true;
        assert_eq!(
            system_notification(&notification, &settings, Some(8), false),
            Some(("需要审批".into(), None))
        );
        settings.notifications.approval = false;
        assert!(system_notification(&notification, &settings, None, false).is_none());
        notification.kind = NotificationKind::TurnFailed;
        assert_eq!(
            system_notification(&notification, &settings, None, false),
            Some(("回合失败".into(), None))
        );
    }
}
