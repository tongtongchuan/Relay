use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use super::model::{
    CodexProbe, ContextUsage, PendingRequest, PendingRequestKind, QueuedMessage, SessionScope,
    ThreadGoal, ThreadLifecycleStatus, ThreadOptions, ThreadSnapshot, TimelineItem,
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
    QueueCompleted,
    GoalCompleted,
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

impl NotificationKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Approval => "Approval requested",
            Self::UserInput => "Input requested",
            Self::TurnCompleted => "Turn completed",
            Self::QueueCompleted => "Queue completed",
            Self::GoalCompleted => "Goal completed",
            Self::TurnFailed => "Turn failed",
        }
    }
}

impl AppNotification {
    pub(super) fn new(
        thread_id: &str,
        title: Option<&str>,
        kind: NotificationKind,
        body: String,
        request_id: Option<String>,
    ) -> Self {
        let title = title
            .map(str::to_owned)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| kind.label().to_string());
        Self {
            kind,
            thread_id: thread_id.to_owned(),
            title,
            body,
            request_id,
        }
    }

    pub(crate) fn for_pending(
        thread_id: &str,
        title: Option<&str>,
        pending: &PendingRequest,
    ) -> Option<Self> {
        pending.waiting_status()?;
        let (kind, body) = notification_for_pending(pending);
        Some(Self::new(
            thread_id,
            title,
            kind,
            body,
            Some(pending.request_id.clone()),
        ))
    }
}

fn notification_for_pending(pending: &PendingRequest) -> (NotificationKind, String) {
    match &pending.kind {
        PendingRequestKind::CommandApproval {
            command, reason, ..
        } => (
            NotificationKind::Approval,
            if !command.trim().is_empty() {
                command.clone()
            } else {
                reason
                    .clone()
                    .unwrap_or_else(|| "Command approval requested".to_string())
            },
        ),
        PendingRequestKind::FileChangeApproval {
            reason, grant_root, ..
        } => (
            NotificationKind::Approval,
            reason
                .clone()
                .or_else(|| grant_root.clone())
                .unwrap_or_else(|| "File change approval requested".to_string()),
        ),
        PendingRequestKind::PermissionsApproval { reason, .. } => (
            NotificationKind::Approval,
            reason
                .clone()
                .unwrap_or_else(|| "Additional permissions requested".to_string()),
        ),
        PendingRequestKind::UserInput { questions, .. } => (
            NotificationKind::UserInput,
            questions
                .first()
                .map(|question| question.question.clone())
                .unwrap_or_else(|| "Codex is waiting for your answer".to_string()),
        ),
        PendingRequestKind::McpElicitation { message, .. } => {
            (NotificationKind::Approval, message.clone())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum ThreadEvent {
    Snapshot {
        snapshot: Box<ThreadSnapshot>,
    },
    TurnUpdated {
        turn: super::history::TurnBoundary,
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
    ContextUsageChanged {
        usage: Option<ContextUsage>,
    },
    GoalChanged {
        goal: Option<ThreadGoal>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        goal_continuation_deferred: bool,
    },
    QueueChanged {
        items: Vec<QueuedMessage>,
    },
    ProjectLocationChanged {
        cwd: String,
        folder_revision: i64,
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
        // Codex is trying again by itself.
        will_retry: bool,
    },
}

impl ThreadEvent {
    pub(super) fn snapshot(snapshot: ThreadSnapshot) -> Self {
        Self::Snapshot {
            snapshot: Box::new(snapshot),
        }
    }

    /// Both full replicas and incremental updates replace the pending request list.
    pub fn pending_count(&self) -> Option<usize> {
        self.pending_requests().map(|requests| {
            requests
                .iter()
                .filter(|r| r.waiting_status().is_some())
                .count()
        })
    }

    pub(crate) fn pending_requests(&self) -> Option<&[PendingRequest]> {
        match self {
            Self::Snapshot { snapshot } => Some(&snapshot.pending_requests),
            Self::PendingRequestsChanged { pending_requests } => Some(pending_requests),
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
        scope: SessionScope,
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

    fn sessions_changed(&self, scope: SessionScope) {
        self.emit(CoreEvent::SessionsChanged { scope });
    }
}
