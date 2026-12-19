use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use super::model::{
    CodexProbe, PendingRequest, QueuedMessage, ThreadGoal, ThreadLifecycleStatus, ThreadOptions,
    ThreadSnapshot, TimelineItem,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CatalogKind {
    Projects,
    Models,
    CollaborationModes,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum NotificationKind {
    Approval,
    UserInput,
    TurnCompleted,
    TurnFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppNotification {
    pub kind: NotificationKind,
    pub thread_id: String,
    pub title: String,
    pub body: String,
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum ThreadEvent {
    Snapshot {
        snapshot: ThreadSnapshot,
    },
    TimelineItemUpsert {
        item: TimelineItem,
    },
    TimelineItemDelta {
        item_id: String,
        delta: String,
    },
    TimelineItemRemove {
        item_id: String,
    },
    StatusChanged {
        status: ThreadLifecycleStatus,
        active_turn_id: Option<String>,
        error: Option<String>,
    },
    PendingRequestsChanged {
        pending_requests: Vec<PendingRequest>,
    },
    GoalChanged {
        goal: Option<ThreadGoal>,
    },
    QueueChanged {
        items: Vec<QueuedMessage>,
    },
    OptionsChanged {
        options: ThreadOptions,
        effective_model: Option<String>,
        effective_reasoning_effort: Option<String>,
    },
    TitleChanged {
        title: String,
    },
    ArchivedChanged {
        archived: bool,
    },
    Notice {
        message: String,
    },
}

impl ThreadEvent {
    /// Both full replicas and incremental updates replace the pending request list.
    pub fn pending_count(&self) -> Option<usize> {
        match self {
            Self::Snapshot { snapshot } => Some(snapshot.pending_requests.len()),
            Self::PendingRequestsChanged { pending_requests } => Some(pending_requests.len()),
            _ => None,
        }
    }
}

/// Single event stream exposed by RelayCore and the Tauri shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
#[tauri_specta(event_name = "core://event")]
pub enum CoreEvent {
    Thread {
        thread_id: String,
        seq: u64,
        event: Box<ThreadEvent>,
    },
    SessionsChanged {
        project_id: i64,
    },
    CatalogChanged {
        catalog: CatalogKind,
    },
    CodexStatus {
        probe: CodexProbe,
    },
    Notification {
        notification: AppNotification,
    },
}

pub trait CoreEventSink: Send + Sync {
    fn emit(&self, event: CoreEvent);

    fn sessions_changed(&self, project_id: i64) {
        self.emit(CoreEvent::SessionsChanged { project_id });
    }
}
