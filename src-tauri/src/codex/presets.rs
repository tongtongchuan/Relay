use std::path::Path;

use crate::core::model::{ApprovalPreset, Attachment, CollaborationModeInfo};

use super::protocol::{
    ApprovalsReviewer, AskForApproval, CollaborationMode, CollaborationSettings, SandboxMode,
    SandboxPolicy, UserInput,
};

#[derive(Debug, Clone)]
pub struct ApprovalWire {
    pub sandbox_mode: SandboxMode,
    pub approval_policy: AskForApproval,
    pub approvals_reviewer: ApprovalsReviewer,
    pub sandbox_policy: SandboxPolicy,
}

pub fn approval_wire(preset: ApprovalPreset, cwd: &str) -> Option<ApprovalWire> {
    Some(match preset {
        // Omitting the complete group lets Codex apply project and managed policies.
        ApprovalPreset::CodexDefault => return None,
        ApprovalPreset::ReadOnly => ApprovalWire {
            sandbox_mode: SandboxMode::ReadOnly,
            approval_policy: AskForApproval::OnRequest,
            approvals_reviewer: ApprovalsReviewer::User,
            sandbox_policy: SandboxPolicy::ReadOnly {
                network_access: false,
            },
        },
        ApprovalPreset::WorkspaceWrite => ApprovalWire {
            sandbox_mode: SandboxMode::WorkspaceWrite,
            approval_policy: AskForApproval::OnRequest,
            approvals_reviewer: ApprovalsReviewer::User,
            sandbox_policy: SandboxPolicy::WorkspaceWrite {
                writable_roots: vec![cwd.to_string()],
                network_access: false,
                exclude_tmpdir_env_var: false,
                exclude_slash_tmp: false,
            },
        },
        ApprovalPreset::AutoReview => ApprovalWire {
            sandbox_mode: SandboxMode::WorkspaceWrite,
            approval_policy: AskForApproval::OnRequest,
            approvals_reviewer: ApprovalsReviewer::AutoReview,
            sandbox_policy: SandboxPolicy::WorkspaceWrite {
                writable_roots: vec![cwd.to_string()],
                network_access: false,
                exclude_tmpdir_env_var: false,
                exclude_slash_tmp: false,
            },
        },
        ApprovalPreset::FullAccess => ApprovalWire {
            sandbox_mode: SandboxMode::DangerFullAccess,
            approval_policy: AskForApproval::Never,
            approvals_reviewer: ApprovalsReviewer::User,
            sandbox_policy: SandboxPolicy::DangerFullAccess,
        },
    })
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
            text_value.push_str(&format!(
                "[Attachment: {} at {}]",
                attachment
                    .name
                    .as_deref()
                    .or_else(|| Path::new(&attachment.path)
                        .file_name()
                        .and_then(|v| v.to_str()))
                    .unwrap_or("file"),
                attachment.path
            ));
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

fn is_image_attachment(attachment: &Attachment) -> bool {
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
    fn maps_all_approval_presets() {
        assert!(approval_wire(ApprovalPreset::CodexDefault, "/tmp/p").is_none());
        let readonly = approval_wire(ApprovalPreset::ReadOnly, "/tmp/p").unwrap();
        assert_eq!(readonly.sandbox_mode, SandboxMode::ReadOnly);
        assert_eq!(readonly.approval_policy, AskForApproval::OnRequest);
        assert_eq!(readonly.approvals_reviewer, ApprovalsReviewer::User);

        let auto = approval_wire(ApprovalPreset::AutoReview, "/tmp/p").unwrap();
        assert_eq!(auto.sandbox_mode, SandboxMode::WorkspaceWrite);
        assert_eq!(auto.approvals_reviewer, ApprovalsReviewer::AutoReview);

        let full = approval_wire(ApprovalPreset::FullAccess, "/tmp/p").unwrap();
        assert_eq!(full.sandbox_mode, SandboxMode::DangerFullAccess);
        assert_eq!(full.approval_policy, AskForApproval::Never);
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
