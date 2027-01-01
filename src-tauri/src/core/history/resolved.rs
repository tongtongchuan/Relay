use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::model::PendingRequestKind;

// Only closed vocabularies can cross into storage. Even approval choice
// names are supplied by the server and can contain arbitrary data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRequest {
    pub category: RequestCategory,
    pub outcome: RequestOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RequestCategory {
    Command,
    FileChange,
    Permissions,
    UserInput,
    McpForm,
    McpUrl,
    Elicitation,
}

impl From<&PendingRequestKind> for RequestCategory {
    fn from(kind: &PendingRequestKind) -> Self {
        match kind {
            PendingRequestKind::CommandApproval { .. } => Self::Command,
            PendingRequestKind::FileChangeApproval { .. } => Self::FileChange,
            PendingRequestKind::PermissionsApproval { .. } => Self::Permissions,
            PendingRequestKind::UserInput { .. } => Self::UserInput,
            PendingRequestKind::McpElicitation { mode, .. } => match mode.as_str() {
                "url" => Self::McpUrl,
                "form" => Self::McpForm,
                _ => Self::Elicitation,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RequestOutcome {
    Accepted,
    AcceptedForSession,
    AcceptedWithRule,
    NetworkRule,
    Declined,
    Cancelled,
    Answered,
    Resolved,
}
