use serde::{Deserialize, Serialize};
use specta::Type;

pub const MIN_CODEX_VERSION: &str = "0.179.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: i64,
    pub display_name: String,
    pub added_at: i64,
    pub sort_order: i64,
    pub removed_at: Option<i64>,
    pub primary_folder_id: String,
    pub folder_revision: i64,
    pub folders: Vec<ProjectFolder>,
}

impl Project {
    pub fn primary_folder(&self) -> Option<&ProjectFolder> {
        self.folders
            .iter()
            .find(|f| f.id == self.primary_folder_id && f.project_id == self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRestoreCandidate {
    pub id: i64,
    pub display_name: String,
    pub removed_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProjectAddResult {
    Added {
        project: Project,
    },
    ChooseRestore {
        candidates: Vec<ProjectRestoreCandidate>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolder {
    pub id: String,
    pub project_id: i64,
    pub path: String,
}

/// One folder in a project settings edit. Existing folders keep their id;
/// new folders omit it. Exactly one folder must be marked as primary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolderEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub path: String,
    #[serde(default)]
    pub primary: bool,
}

/// The complete project settings page is validated and committed together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettingsUpdate {
    pub project_id: i64,
    pub display_name: String,
    pub expected_folder_revision: i64,
    pub folders: Vec<ProjectFolderEdit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DirectorySource {
    Relay,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
    pub id: i64,
    pub path: String,
    pub source: DirectorySource,
    #[serde(skip)]
    pub(crate) identity: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ConversationTarget {
    NewIndependent,
    NewProject { project_id: i64 },
    Session { thread_id: String },
}

impl ConversationTarget {
    pub fn project(project_id: i64) -> Self {
        Self::NewProject { project_id }
    }

    pub fn session(thread_id: &str) -> Self {
        Self::Session {
            thread_id: thread_id.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SessionScope {
    Independent,
    Project { project_id: i64 },
}

impl SessionScope {
    pub fn project_id(self) -> Option<i64> {
        match self {
            Self::Independent => None,
            Self::Project { project_id } => Some(project_id),
        }
    }
}

/// A resolved snapshot. An independent draft has no location before allocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionLocation {
    pub scope: SessionScope,
    pub cwd: String,
    /// All configured folders for a project, or the single working folder of
    /// an independent conversation.
    pub roots: Vec<String>,
    /// Roots that passed validation at resolution time and may be used now.
    pub available_roots: Vec<String>,
    /// Configured roots that are currently missing, replaced or redirected.
    pub unavailable_roots: Vec<String>,
    pub folder_revision: Option<i64>,
    pub directory: Option<Directory>,
}

impl SessionLocation {
    pub fn directory_id(&self) -> Option<i64> {
        self.directory.as_ref().map(|directory| directory.id)
    }

    pub fn owns(&self, session: &Session) -> bool {
        self.scope == session.scope() && self.directory_id() == session.directory_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ItemPosition {
    pub turn_id: String,
    pub item_id: String,
}

/// A whole-turn choice must be explicit. Never widen a message request if
/// history has changed since the timeline was rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ForkBoundary {
    BeforeInput,
    ThroughReply,
    BeforeTurn,
    ThroughTurn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ForkPoint {
    pub position: ItemPosition,
    pub boundary: ForkBoundary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReadingState {
    pub anchor: Option<ItemPosition>,
    pub offset: i64,
    pub at_bottom: bool,
    pub last_read: Option<ItemPosition>,
    pub manual_unread: bool,
    #[serde(default)]
    pub auto_unread: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_unread: Option<ItemPosition>,
    // Fall back near the old position if history was compacted.
    #[serde(default)]
    pub anchor_index: Option<u32>,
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
    pub project_id: Option<i64>,
    pub directory_id: Option<i64>,
    pub fork_position: Option<ItemPosition>,
    pub forked_from: Option<String>,
    pub created_at: i64,
    pub archived_at: Option<i64>,
    pub codex_archive_pending: bool,
    pub missing: bool,
    pub options: ThreadOptions,
    pub last_opened_at: Option<i64>,
    pub last_sent_at: Option<i64>,
    pub pin_order: Option<i64>,
    pub reading_state: Option<ReadingState>,
}

impl Session {
    pub(crate) fn is_fork_without_input(&self) -> bool {
        self.forked_from.is_some() && self.last_sent_at.is_none()
    }

    pub fn new(
        thread_id: String,
        location: &SessionLocation,
        options: ThreadOptions,
        created_at: i64,
    ) -> Self {
        Self {
            thread_id,
            options,
            created_at,
            project_id: location.scope.project_id(),
            directory_id: location.directory_id(),
            fork_position: None,
            forked_from: None,
            archived_at: None,
            codex_archive_pending: false,
            missing: false,
            last_opened_at: None,
            last_sent_at: None,
            pin_order: None,
            reading_state: None,
        }
    }

    pub fn scope(&self) -> SessionScope {
        match self.project_id {
            Some(project_id) => SessionScope::Project { project_id },
            None => SessionScope::Independent,
        }
    }

    pub fn validate(&self) -> super::errors::CoreResult<()> {
        if self.thread_id.trim().is_empty()
            || self.project_id.is_some() == self.directory_id.is_some()
        {
            return Err(super::errors::CoreError::invalid_request(
                "Expected a thread and exactly one project or directory",
            ));
        }
        Ok(())
    }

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

/// Project defaults. The permission hint is for display only and cannot
/// reproduce Codex's native policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CodexDefaults {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub approval_preset: Option<ApprovalPreset>,
}

/// None inherits the session preset (or the app setting before creation).
/// A selection (including AppDefault) is consumed once applied to the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DraftApproval {
    AppDefault,
    #[serde(untagged)]
    Preset(ApprovalPreset),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct DraftOptions {
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub approval_preset: Option<DraftApproval>,
    pub plan_mode: bool,
}

impl DraftOptions {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn resolve(
        &self,
        app_default: ApprovalPreset,
        session: Option<ApprovalPreset>,
    ) -> ThreadOptions {
        ThreadOptions {
            model: self.model.clone(),
            thinking: self.thinking.clone(),
            approval_preset: match self.approval_preset {
                Some(DraftApproval::Preset(preset)) => preset,
                Some(DraftApproval::AppDefault) => app_default,
                None => session.unwrap_or(app_default),
            },
            plan_mode: self.plan_mode,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TextSelection {
    pub anchor: u32,
    pub focus: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceAuthor {
    User,
    Assistant,
    Plan,
    Tool,
}

impl ReferenceAuthor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Plan => "plan",
            Self::Tool => "tool",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceAttachment {
    /// UTF-16 offsets in the picker's joined body, before selecting an excerpt.
    pub start: u32,
    pub end: u32,
    pub index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceSnapshot {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachment_spans: Vec<ReferenceAttachment>,
    /// Timeline selections can include earlier blocks omitted by the picker.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_reference_blocks: bool,
    #[serde(default)]
    pub title: String,
    /// Only explicit names are safe to include in a destination export.
    /// Older snapshots may contain the first line of a private message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_is_explicit: bool,
    pub project_name: Option<String>,
    /// Rendered selection offset excluding whitespace, as in SearchHit.
    pub compact_start: Option<u32>,
    pub thread_id: String,
    pub position: ItemPosition,
    pub selection: Option<TextSelection>,
    pub author: ReferenceAuthor,
    pub text: String,
}

/// Serialized as a canonical hyphenated UUID in IPC, drafts and receipt keys.
pub type SubmissionId = uuid::Uuid;

/// Input shared by draft persistence and first delivery. Missing options inherit defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DraftInput {
    /// Stable across retries and restarts, independent of the editor revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submission_id: Option<SubmissionId>,
    /// The first message doubles as the requested Goal after acknowledgement.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_goal: bool,
    pub text: String,
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "DraftOptions::is_default")]
    pub options: DraftOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<TextSelection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<ReferenceSnapshot>,
}

impl DraftInput {
    pub(crate) fn required_submission_id(&self) -> super::errors::CoreResult<SubmissionId> {
        self.submission_id
            .ok_or_else(|| super::errors::CoreError::invalid_request("Missing draft submission id"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FirstDelivery {
    Reserved,
    Allocated,
    Starting,
    Created,
    Uncertain,
    Accepted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FirstRecovery {
    pub phase: FirstDelivery,
    pub thread_id: Option<String>,
    pub session_approval_preset: Option<ApprovalPreset>,
    pub can_retry: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<FirstRecovery>,
    /// Held drafts with an unresolved delivery are read-only until it is settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_receipt_id: Option<String>,
    pub target: ConversationTarget,
    pub revision: i64,
    pub input: DraftInput,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueueContext {
    pub cwd: String,
    pub roots: Vec<String>,
    pub approval_preset: ApprovalPreset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum QueuePause {
    Manual,
    Stopped,
    Failed,
    Blocked,
    Images,
    Uncertain,
    Configuration { context: QueueContext },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryReceipt {
    pub client_id: String,
    pub thread_id: String,
    pub revision: Option<i64>,
    pub queue_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReceiptAction {
    Check,
    Retry,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ReceiptOutcome {
    Unknown,
    GoalFailed,
    Delivered,
    Retried,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<QueuePause>,
    pub id: i64,
    pub thread_id: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub created_at: i64,
    pub order_index: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<ReferenceSnapshot>,
    #[serde(default)]
    pub delivery_uncertain: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SidebarLayout {
    pub width: u16,
    pub pinned_collapsed: bool,
    pub projects_collapsed: bool,
    pub independent_collapsed: bool,
    pub collapsed_projects: Vec<i64>,
    pub expanded_projects: Vec<i64>,
}

impl Default for SidebarLayout {
    fn default() -> Self {
        Self {
            width: 272,
            pinned_collapsed: false,
            projects_collapsed: false,
            independent_collapsed: false,
            collapsed_projects: Vec::new(),
            expanded_projects: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SidebarChange {
    Pin {
        thread_id: String,
        pinned: bool,
    },
    MovePin {
        thread_id: String,
        target_id: String,
    },
    MoveProject {
        project_id: i64,
        target_id: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CodexHomeSource {
    Custom,
    Environment,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CodexHome {
    pub path: String,
    pub source: CodexHomeSource,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SourceEditor {
    #[default]
    System,
    VsCode,
    Cursor,
    Zed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct NotificationSettings {
    pub approval: bool,
    pub user_input: bool,
    pub turn_completed: bool,
    pub queue_completed: bool,
    pub goal_completed: bool,
    pub turn_failed: bool,
    pub hide_content: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            approval: true,
            user_input: true,
            turn_completed: true,
            queue_completed: true,
            goal_completed: true,
            turn_failed: true,
            hide_content: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub notifications: NotificationSettings,
    pub muted_project_ids: Vec<i64>,
    /// Saved override for the next launch. The current process stays pinned.
    pub codex_home: Option<String>,
    pub active_codex_home: Option<CodexHome>,
    pub next_codex_home: Option<CodexHome>,
    pub independent_root: Option<String>,
    pub last_independent_draft: bool,
    pub theme: Theme,
    pub source_editor: SourceEditor,
    pub language: Language,
    pub default_approval_preset: ApprovalPreset,
    pub codex_path: Option<String>,
    pub last_project_id: Option<i64>,
    pub last_thread_id: Option<String>,
    pub sidebar_visible: bool,
    pub sidebar_layout: SidebarLayout,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            notifications: NotificationSettings::default(),
            muted_project_ids: Vec::new(),
            codex_home: None,
            active_codex_home: None,
            next_codex_home: None,
            independent_root: None,
            last_independent_draft: false,
            theme: Theme::System,
            source_editor: SourceEditor::default(),
            language: Language::System,
            default_approval_preset: ApprovalPreset::CodexDefault,
            codex_path: None,
            last_project_id: None,
            last_thread_id: None,
            sidebar_visible: true,
            sidebar_layout: SidebarLayout::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsUpdate {
    pub notifications: Option<NotificationSettings>,
    pub muted_project_ids: Option<Vec<i64>>,
    pub codex_home: Option<String>,
    pub clear_codex_home: bool,
    pub independent_root: Option<String>,
    pub clear_independent_root: bool,
    pub theme: Option<Theme>,
    pub source_editor: Option<SourceEditor>,
    pub language: Option<Language>,
    pub default_approval_preset: Option<ApprovalPreset>,
    pub codex_path: Option<String>,
    pub clear_codex_path: bool,
    pub last_project_id: Option<i64>,
    pub clear_last_project: bool,
    pub last_thread_id: Option<String>,
    pub clear_last_thread: bool,
    pub sidebar_visible: Option<bool>,
    pub sidebar_layout: Option<SidebarLayout>,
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
    /// Path relative to `root`, as reported by Codex.
    pub path: String,
    /// Absolute path joined from `root` and `path` for unambiguous references.
    pub absolute_path: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_path: Option<String>,
    pub kind: String,
    pub diff: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SubAgentState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub thread_id: String,
    pub status: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
#[serde(rename_all_fields = "camelCase")]
pub enum TimelineItemKind {
    UserMessage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client_id: Option<String>,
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
    /// Assistant message phase as emitted by Codex. Older models omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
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

impl PendingRequest {
    pub(crate) fn waiting_status(&self) -> Option<ThreadLifecycleStatus> {
        match self.kind {
            PendingRequestKind::UserInput {
                is_blocking: false, ..
            } => None,
            PendingRequestKind::UserInput { .. } => Some(ThreadLifecycleStatus::WaitingInput),
            _ => Some(ThreadLifecycleStatus::WaitingApproval),
        }
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ContextSource {
    Live,
    Historical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ContextUsage {
    pub used: i64,
    pub capacity: Option<i64>,
    pub source: ContextSource,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TurnUsage {
    pub turn_id: String,
    pub usage: ContextUsage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSnapshot {
    pub thread_id: String,
    pub project_id: Option<i64>,
    pub directory_id: Option<i64>,
    /// Project folder revision this runtime currently uses.
    pub folder_revision: Option<i64>,
    /// Primary folder acknowledged by Codex, which can lag project settings.
    pub project_cwd: Option<String>,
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
    pub context_usage: Option<ContextUsage>,
    pub goal: Option<ThreadGoal>,
    /// A fork can inherit an active Goal while Codex waits for the first input.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub goal_continuation_deferred: bool,
    pub items: Vec<TimelineItem>,
    pub turns: Vec<super::history::TurnBoundary>,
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
pub enum DeliveryIntent {
    Send,
    Queue { expected_turn_id: String },
    Steer { expected_turn_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SendOutcome {
    Steered,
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
