use std::path::Path;

use crate::core::model::{ApprovalPreset, Attachment, CollaborationModeInfo, ThreadOptions};

use super::protocol::{
    ApprovalsReviewer, AskForApproval, CollaborationMode, CollaborationSettings, SandboxMode,
    SandboxPolicy, ThreadApproval, ThreadConfig, ThreadOverrides, TurnApproval, UserInput,
};

fn thread_approval(preset: ApprovalPreset) -> Option<ThreadApproval> {
    use ApprovalPreset::*;
    use ApprovalsReviewer::{AutoReview as Auto, User};
    use AskForApproval::{Never, OnRequest};
    let (sandbox, approval_policy, approvals_reviewer) = match preset {
        CodexDefault => return None,
        ReadOnly => (SandboxMode::ReadOnly, OnRequest, User),
        WorkspaceWrite => (SandboxMode::WorkspaceWrite, OnRequest, User),
        AutoReview => (SandboxMode::WorkspaceWrite, OnRequest, Auto),
        FullAccess => (SandboxMode::DangerFullAccess, Never, User),
    };
    Some(ThreadApproval {
        sandbox,
        approval_policy,
        approvals_reviewer,
    })
}

/// Codex trusts the folder of a thread that starts with write access, without asking and
/// for good. It then runs the programs named in the folder's own `.codex/config.toml`.
/// So every thread starts as read only, and each turn carries the chosen sandbox.
fn start_read_only(approval: ThreadApproval) -> ThreadApproval {
    ThreadApproval {
        sandbox: SandboxMode::ReadOnly,
        ..approval
    }
}

pub fn thread_overrides(options: &ThreadOptions) -> ThreadOverrides {
    ThreadOverrides {
        model: options.model.clone(),
        config: options
            .thinking
            .clone()
            .map(|model_reasoning_effort| ThreadConfig {
                model_reasoning_effort,
            }),
        approval: thread_approval(options.approval_preset).map(start_read_only),
    }
}

/// The selected policy covers every currently available folder of the
/// conversation. Never widen it to a shared parent directory.
pub fn turn_approval(preset: ApprovalPreset, roots: &[String]) -> Option<TurnApproval> {
    let ThreadApproval {
        sandbox,
        approval_policy,
        approvals_reviewer,
    } = thread_approval(preset)?;
    let sandbox_policy = match sandbox {
        SandboxMode::ReadOnly => SandboxPolicy::ReadOnly {
            network_access: false,
        },
        SandboxMode::WorkspaceWrite => SandboxPolicy::WorkspaceWrite {
            writable_roots: roots.to_vec(),
            network_access: false,
            exclude_tmpdir_env_var: false,
            exclude_slash_tmp: false,
        },
        SandboxMode::DangerFullAccess => SandboxPolicy::DangerFullAccess,
    };
    Some(TurnApproval {
        approval_policy,
        approvals_reviewer,
        sandbox_policy,
    })
}

pub(super) fn approval_hint(
    sandbox: Option<&str>,
    policy: Option<&str>,
    reviewer: Option<&str>,
) -> Option<ApprovalPreset> {
    match (sandbox?, policy?, reviewer.unwrap_or("user")) {
        ("read-only" | "readOnly", "on-request", "user") => Some(ApprovalPreset::ReadOnly),
        ("workspace-write" | "workspaceWrite", "on-request", "user") => {
            Some(ApprovalPreset::WorkspaceWrite)
        }
        ("workspace-write" | "workspaceWrite", "on-request", "auto_review") => {
            Some(ApprovalPreset::AutoReview)
        }
        ("danger-full-access" | "dangerFullAccess", "never", _) => Some(ApprovalPreset::FullAccess),
        _ => None,
    }
}

pub fn plan_mode_available(modes: &[CollaborationModeInfo]) -> bool {
    modes.iter().any(|mode| {
        mode.mode
            .as_deref()
            .map(|value| value.eq_ignore_ascii_case("plan"))
            .unwrap_or(false)
            || mode.name.eq_ignore_ascii_case("plan")
    })
}

pub fn build_collaboration_mode(
    plan_mode: bool,
    model: String,
    reasoning_effort: Option<String>,
) -> CollaborationMode {
    CollaborationMode {
        mode: if plan_mode { "plan" } else { "default" }.to_string(),
        settings: CollaborationSettings {
            model,
            reasoning_effort,
            developer_instructions: None,
        },
    }
}

pub fn build_user_input(text: &str, attachments: &[Attachment]) -> Vec<UserInput> {
    let mut input = Vec::new();
    let mut text_value = text.to_string();
    let mut images = Vec::new();

    for attachment in attachments {
        if is_image_attachment(attachment) {
            images.push(UserInput::LocalImage {
                path: attachment.path.clone(),
                detail: None,
            });
        } else {
            if !text_value.is_empty() && !text_value.ends_with('\n') {
                text_value.push('\n');
            }
            let name = attachment
                .name
                .as_deref()
                .and_then(super::mapping::display_name)
                .or_else(|| super::mapping::display_name(&attachment.path))
                .unwrap_or_else(|| "file".into());
            // Keep a path with line breaks inside a single, reversible marker.
            let path = if attachment.path.contains(['\n', '\r']) {
                serde_json::to_string(&attachment.path).expect("string serialization")
            } else {
                attachment.path.clone()
            };
            text_value.push_str(&format!("[Attachment: {name} at {path}]"));
        }
    }

    if !text_value.is_empty() {
        input.push(UserInput::Text {
            text: text_value,
            text_elements: Vec::new(),
        });
    }
    input.extend(images);
    input
}

pub(crate) fn is_image_attachment(attachment: &Attachment) -> bool {
    attachment
        .mime_type
        .as_deref()
        .map(|mime| mime.starts_with("image/"))
        .unwrap_or(false)
        || Path::new(&attachment.path)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
                )
            })
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_presets_round_trip_through_thread_and_turn_permissions() {
        use super::super::mapping::thread_approval_hint;
        use super::super::protocol::ThreadPermissions;
        use serde_json::to_value;

        assert!(thread_approval(ApprovalPreset::CodexDefault).is_none());
        assert!(turn_approval(ApprovalPreset::CodexDefault, &["/tmp/p".into()]).is_none());
        for preset in [
            ApprovalPreset::ReadOnly,
            ApprovalPreset::WorkspaceWrite,
            ApprovalPreset::AutoReview,
            ApprovalPreset::FullAccess,
        ] {
            let thread = to_value(thread_approval(preset)).unwrap();
            let turn = to_value(turn_approval(preset, &["/tmp/p".into()])).unwrap();
            let mut permissions: ThreadPermissions = serde_json::from_value(thread).unwrap();
            assert_eq!(thread_approval_hint(&permissions), Some(preset));
            assert_eq!(turn["approvalPolicy"], permissions.approval_policy);
            assert_eq!(turn["approvalsReviewer"], permissions.approvals_reviewer);
            permissions.sandbox = turn["sandboxPolicy"].clone();
            assert_eq!(thread_approval_hint(&permissions), Some(preset));
        }
    }

    #[test]
    fn threads_start_read_only_and_turns_carry_the_chosen_sandbox() {
        use serde_json::to_value;

        for (preset, sandbox) in [
            (ApprovalPreset::ReadOnly, "readOnly"),
            (ApprovalPreset::WorkspaceWrite, "workspaceWrite"),
            (ApprovalPreset::AutoReview, "workspaceWrite"),
            (ApprovalPreset::FullAccess, "dangerFullAccess"),
        ] {
            let options = ThreadOptions {
                approval_preset: preset,
                ..Default::default()
            };
            let start = to_value(thread_overrides(&options)).unwrap();
            let turn = to_value(turn_approval(preset, &["/tmp/p".into()])).unwrap();
            assert_eq!(start["sandbox"], "read-only", "{preset:?}");
            assert_eq!(turn["sandboxPolicy"]["type"], sandbox, "{preset:?}");
            assert_eq!(start["approvalPolicy"], turn["approvalPolicy"]);
            assert_eq!(start["approvalsReviewer"], turn["approvalsReviewer"]);
        }

        let default = ThreadOptions {
            approval_preset: ApprovalPreset::CodexDefault,
            ..Default::default()
        };
        assert!(thread_overrides(&default).approval.is_none());
    }

    #[test]
    fn every_preset_uses_all_project_roots_with_its_own_review_policy() {
        use serde_json::to_value;
        let roots = vec![
            "/work/report".to_string(),
            "/work/research".to_string(),
            "/work/history".to_string(),
        ];
        assert!(turn_approval(ApprovalPreset::CodexDefault, &roots).is_none());

        let read_only = to_value(turn_approval(ApprovalPreset::ReadOnly, &roots)).unwrap();
        assert_eq!(read_only["sandboxPolicy"]["type"], "readOnly");
        assert_eq!(read_only["approvalPolicy"], "on-request");
        assert_eq!(read_only["approvalsReviewer"], "user");
        assert!(read_only["sandboxPolicy"].get("writableRoots").is_none());

        for (preset, reviewer) in [
            (ApprovalPreset::WorkspaceWrite, "user"),
            (ApprovalPreset::AutoReview, "auto_review"),
        ] {
            let turn = to_value(turn_approval(preset, &roots)).unwrap();
            assert_eq!(turn["sandboxPolicy"]["type"], "workspaceWrite");
            assert_eq!(
                turn["sandboxPolicy"]["writableRoots"],
                serde_json::json!(roots)
            );
            assert_eq!(turn["approvalPolicy"], "on-request");
            assert_eq!(turn["approvalsReviewer"], reviewer);
        }

        let full = to_value(turn_approval(ApprovalPreset::FullAccess, &roots)).unwrap();
        assert_eq!(full["sandboxPolicy"]["type"], "dangerFullAccess");
        assert_eq!(full["approvalPolicy"], "never");
        assert_eq!(full["approvalsReviewer"], "user");
    }

    #[test]
    fn builds_text_and_local_image_inputs() {
        let attachments = vec![Attachment {
            id: "a".into(),
            path: "/tmp/shot.png".into(),
            name: Some("shot.png".into()),
            mime_type: Some("image/png".into()),
        }];
        let input = build_user_input("hello", &attachments);
        assert_eq!(input.len(), 2);
        assert!(matches!(input[0], UserInput::Text { .. }));
        assert!(matches!(input[1], UserInput::LocalImage { .. }));
    }
}
