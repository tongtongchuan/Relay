use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::model::{PendingRequestKind, PendingResponse};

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

impl RequestOutcome {
    pub(crate) fn submitted(kind: &PendingRequestKind, response: &PendingResponse) -> Self {
        let decision = match response {
            PendingResponse::Approval { decision } => match kind {
                PendingRequestKind::CommandApproval { decisions, .. } => decisions
                    .iter()
                    .find(|choice| choice.id == *decision)
                    .map(|choice| choice.kind.as_str())
                    .unwrap_or_default(),
                _ => decision.as_str(),
            },
            PendingResponse::Permissions { decision, scope } => {
                if decision == "accept" && scope.as_deref() == Some("session") {
                    return Self::AcceptedForSession;
                }
                decision.as_str()
            }
            PendingResponse::Elicitation { action, .. } => action.as_str(),
            PendingResponse::UserInput { .. } => return Self::Answered,
        };
        match decision {
            "accept" => Self::Accepted,
            "acceptForSession" => Self::AcceptedForSession,
            "acceptWithExecpolicyAmendment" => Self::AcceptedWithRule,
            "applyNetworkPolicyAmendment" => Self::NetworkRule,
            "decline" => Self::Declined,
            "cancel" => Self::Cancelled,
            _ => Self::Resolved,
        }
    }
}
