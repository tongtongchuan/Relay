use serde::{Deserialize, Serialize};
use specta::Type;

pub const MIN_CODEX_VERSION: &str = "0.179.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: i64,
    pub path: String,
    pub display_name: String,
    pub added_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalPreset {
    CodexDefault,
    #[default]
    ReadOnly,
    WorkspaceWrite,
    AutoReview,
    FullAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub enum Language {
    #[default]
    System,
    ZhCn,
    En,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct ThreadOptions {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub approval_preset: ApprovalPreset,
    pub plan_mode: bool,
}

impl Default for ThreadOptions {
    fn default() -> Self {
        Self {
            model: None,
            thinking: None,
            approval_preset: ApprovalPreset::ReadOnly,
            plan_mode: false,
        }
    }
}

/// Acknowledges one options edit at the sequence of its OptionsChanged event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadOptionsUpdate {
    pub options: ThreadOptions,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub thread_id: String,
    pub project_id: i64,
    pub forked_from: Option<String>,
    pub created_at: i64,
    pub archived_at: Option<i64>,
    pub codex_archive_pending: bool,
    pub missing: bool,
    pub options: ThreadOptions,
    pub last_opened_at: Option<i64>,
}

impl Session {
    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session: Session,
    pub title: String,
    pub preview: String,
    pub updated_at: Option<i64>,
    pub codex_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub path: String,
    pub name: Option<String>,
    pub mime_type: Option<String>,
}

/// Only presentation hints from Codex. Never send these as explicit overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CodexDefaults {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub approval_preset: Option<ApprovalPreset>,
}

/// An unset preset follows the app setting until the first message is sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct DraftOptions {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub approval_preset: Option<ApprovalPreset>,
    pub plan_mode: bool,
}

impl DraftOptions {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn resolve(self, default_approval_preset: ApprovalPreset) -> ThreadOptions {
        ThreadOptions {
            model: self.model,
            thinking: self.thinking,
            approval_preset: self.approval_preset.unwrap_or(default_approval_preset),
            plan_mode: self.plan_mode,
        }
    }
}

/// Input shared by draft persistence and first delivery. Missing options inherit defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DraftInput {
    pub text: String,
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "DraftOptions::is_default")]
    pub options: DraftOptions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub project_id: i64,
    pub text: String,
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<DraftOptions>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: i64,
    pub thread_id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub created_at: i64,
    pub order_index: i64,
    #[serde(default)]
    pub delivery_uncertain: bool,
    /// The model that would get this message cannot read its images.
    #[serde(default)]
    pub held_for_images: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: Theme,
    pub language: Language,
    pub default_approval_preset: ApprovalPreset,
    pub codex_path: Option<String>,
    pub last_project_id: Option<i64>,
    pub last_thread_id: Option<String>,
    pub sidebar_visible: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            language: Language::System,
            default_approval_preset: ApprovalPreset::CodexDefault,
            codex_path: None,
            last_project_id: None,
            last_thread_id: None,
            sidebar_visible: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsUpdate {
    pub theme: Option<Theme>,
    pub language: Option<Language>,
    pub default_approval_preset: Option<ApprovalPreset>,
    pub codex_path: Option<String>,
    pub clear_codex_path: bool,
    pub last_project_id: Option<i64>,
    pub clear_last_project: bool,
    pub last_thread_id: Option<String>,
    pub clear_last_thread: bool,
    pub sidebar_visible: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CodexProbeStatus {
    Ready,
    Missing,
    VersionTooOld,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CodexProbe {
    pub status: CodexProbeStatus,
    pub executable_path: Option<String>,
    pub version: Option<String>,
    pub minimum_version: String,
    pub login_status: Option<String>,
    pub app_server_ready: bool,
    pub detail: Option<String>,
}

impl CodexProbe {
    pub fn ready(executable_path: String, version: String, login_status: Option<String>) -> Self {
        Self {
            status: CodexProbeStatus::Ready,
            executable_path: Some(executable_path),
            version: Some(version),
            minimum_version: MIN_CODEX_VERSION.to_string(),
            login_status,
            app_server_ready: true,
            detail: None,
        }
    }

    pub fn failed(
        status: CodexProbeStatus,
        executable_path: Option<String>,
        version: Option<String>,
        login_status: Option<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            status,
            executable_path,
            version,
            minimum_version: MIN_CODEX_VERSION.to_string(),
            login_status,
            app_server_ready: false,
            detail: Some(detail.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningEffortOption {
    pub reasoning_effort: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub model: String,
    pub display_name: String,
    pub description: String,
    pub default_reasoning_effort: String,
    pub supported_reasoning_efforts: Vec<ReasoningEffortOption>,
    pub is_default: bool,
    pub hidden: bool,
    pub supports_images: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollaborationModeInfo {
    pub name: String,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileSearchResult {
    pub path: String,
    pub file_name: String,
    pub root: String,
    pub match_type: String,
    pub score: i64,
    pub indices: Option<Vec<i64>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMetadata {
    pub id: String,
    pub title: Option<String>,
    pub preview: String,
    pub cwd: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub parent_thread_id: Option<String>,
    pub forked_from_id: Option<String>,
    pub agent_nickname: Option<String>,
    pub agent_role: Option<String>,
    pub status: String,
    pub archived: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadGoal {
    pub thread_id: String,
    pub objective: String,
    pub status: String,
    pub token_budget: Option<i64>,
    pub tokens_used: i64,
    pub time_used_seconds: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: String,
    pub kind: String,
    pub diff: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubAgentState {
    pub thread_id: String,
    pub status: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum TimelineItemKind {
    UserMessage {
        text: String,
        attachments: Vec<Attachment>,
    },
    AssistantMessage {
        text: String,
    },
    Reasoning {
        summary: String,
        content: String,
    },
    CommandExecution {
        command: String,
        cwd: String,
        status: String,
        output: Option<String>,
        exit_code: Option<i32>,
        duration_ms: Option<i64>,
    },
    FileChange {
        files: Vec<FileDiff>,
        status: String,
    },
    McpToolCall {
        server: String,
        tool: String,
        arguments_json: String,
        status: String,
        result_json: Option<String>,
        error: Option<String>,
    },
    DynamicToolCall {
        tool: String,
        namespace: Option<String>,
        arguments_json: String,
        status: String,
        output_json: Option<String>,
        success: Option<bool>,
    },
    Plan {
        text: String,
    },
    ContextCompaction,
    SubAgentActivity {
        child_thread_id: String,
        tool: String,
        status: String,
        prompt: Option<String>,
        model: Option<String>,
        reasoning_effort: Option<String>,
        agents: Vec<SubAgentState>,
    },
    Image {
        path: String,
    },
    Unknown {
        item_type: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TimelineItem {
    pub id: String,
    pub turn_id: Option<String>,
    pub created_at: i64,
    pub kind: TimelineItemKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UserQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    pub is_other: bool,
    pub is_secret: bool,
}

/// The id is meaningful only within this pending request. Multiple choices
/// can have the same kind but propose different changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalChoice {
    pub id: String,
    pub kind: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum PendingRequestKind {
    CommandApproval {
        item_id: String,
        turn_id: String,
        command: String,
        cwd: Option<String>,
        reason: Option<String>,
        decisions: Vec<ApprovalChoice>,
    },
    FileChangeApproval {
        item_id: String,
        turn_id: String,
        reason: Option<String>,
        grant_root: Option<String>,
        decisions: Vec<ApprovalChoice>,
    },
    PermissionsApproval {
        item_id: String,
        turn_id: String,
        cwd: String,
        reason: Option<String>,
        permissions_json: String,
        decisions: Vec<ApprovalChoice>,
    },
    UserInput {
        item_id: String,
        turn_id: String,
        questions: Vec<UserQuestion>,
        is_blocking: bool,
    },
    McpElicitation {
        server_name: String,
        mode: String,
        message: String,
        schema_json: Option<String>,
        url: Option<String>,
        elicitation_id: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingRequest {
    pub request_id: String,
    pub created_at: i64,
    pub kind: PendingRequestKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuestionAnswer {
    pub question_id: String,
    pub answers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum PendingResponse {
    Approval {
        decision: String,
    },
    Permissions {
        decision: String,
        scope: Option<String>,
    },
    UserInput {
        answers: Vec<QuestionAnswer>,
    },
    Elicitation {
        action: String,
        content_json: Option<String>,
        meta_json: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub enum ThreadLifecycleStatus {
    #[default]
    Idle,
    Starting,
    Running,
    WaitingApproval,
    WaitingInput,
    Error,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSnapshot {
    pub thread_id: String,
    pub project_id: Option<i64>,
    pub parent_thread_id: Option<String>,
    pub read_only: bool,
    pub title: Option<String>,
    pub status: ThreadLifecycleStatus,
    pub options: ThreadOptions,
    pub effective_model: Option<String>,
    pub effective_reasoning_effort: Option<String>,
    /// Permissions reported by Codex when starting or resuming the thread.
    /// A presentation hint only, never an override for a subsequent turn.
    pub codex_approval_preset: Option<ApprovalPreset>,
    pub goal: Option<ThreadGoal>,
    pub items: Vec<TimelineItem>,
    pub pending_requests: Vec<PendingRequest>,
    pub queue: Vec<QueuedMessage>,
    pub active_turn_id: Option<String>,
    pub last_interrupted: bool,
    pub last_error: Option<String>,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum SendOutcome {
    TurnStarted { turn_id: Option<String> },
    Queued { item: QueuedMessage },
    Compacted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub configured: bool,
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub platform: String,
}
