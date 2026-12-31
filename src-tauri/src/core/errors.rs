use serde::{Deserialize, Serialize};
use specta::Type;

pub mod codes {
    pub const DIRECTORY_OVERLAP: &str = "directory.overlap";
    pub const DIRECTORY_INVALID: &str = "directory.invalid";
    pub const ALREADY_SENT: &str = "thread.already_sent";
    pub const INPUT_TOO_LARGE: &str = "thread.input_too_large";
    pub const PERMISSIONS_RESET: &str = "thread.permissions_reset";
    pub const OPTIONS_INVALID: &str = "thread.options_invalid";
    pub const START_UNCERTAIN: &str = "thread.start_uncertain";
    pub const CODEX_HOME_CHANGED: &str = "codex.home_changed";
    pub const CODEX_HOME_INVALID: &str = "codex.home_invalid";
    pub const CODEX_MISSING: &str = "codex.missing";
    pub const CODEX_VERSION_TOO_OLD: &str = "codex.version_too_old";
    pub const CODEX_NOT_LOGGED_IN: &str = "codex.not_logged_in";
    pub const CODEX_UNAVAILABLE: &str = "codex.unavailable";
    pub const CODEX_PROTOCOL_ERROR: &str = "codex.protocol_error";
    pub const CODEX_PROCESS_EXITED: &str = "codex.process_exited";
    pub const PROJECT_BUSY: &str = "project.busy";
    pub const OPTIONS_BUSY: &str = "thread.options_busy";
    pub const PROJECT_NOT_FOUND: &str = "project.not_found";
    pub const PROJECT_PATH_INVALID: &str = "project.path_invalid";
    pub const PROJECT_ALREADY_EXISTS: &str = "project.already_exists";
    pub const PROJECT_CONFLICT: &str = "project.conflict";
    pub const PROJECT_REOPEN_REQUIRED: &str = "project.reopen_required";
    pub const PROJECT_MULTI_ROOT_UNSUPPORTED: &str = "project.multi_root_unsupported";
    pub const SESSION_NOT_FOUND: &str = "thread.not_found";
    pub const SESSION_MISSING: &str = "thread.missing";
    pub const HISTORY_INCOMPLETE: &str = "thread.history_incomplete";
    pub const FORK_BUSY: &str = "fork.busy";
    pub const FORK_POSITION: &str = "fork.position";
    pub const FORK_UNSUPPORTED: &str = "fork.unsupported";
    pub const FORK_UNVERIFIED: &str = "fork.unverified";
    pub const FORK_UNCERTAIN: &str = "fork.uncertain";
    pub const FORK_CREATED: &str = "fork.created";
    pub const THREAD_NOT_READY: &str = "thread.not_ready";
    pub const THREAD_NOT_ACTIVE: &str = "thread.not_active";
    pub const DELIVERY_UNCERTAIN: &str = "thread.delivery_uncertain";
    pub const THREAD_READ_ONLY: &str = "thread.read_only";
    pub const ARCHIVE_STARTING: &str = "archive.starting";
    pub const ARCHIVE_RUNNING: &str = "archive.running";
    pub const ARCHIVE_WAITING: &str = "archive.waiting";
    pub const THREAD_BUSY: &str = "thread.busy";
    pub const APPROVAL_NOT_PENDING: &str = "approval.not_pending";
    pub const QUESTION_INVALID_RESPONSE: &str = "question.invalid_response";
    pub const INVALID_REQUEST: &str = "request.invalid";
    pub const STORE_ERROR: &str = "store.error";
    pub const IO_ERROR: &str = "io.error";
    pub const ATTACHMENT_INVALID: &str = "attachment.invalid";
    pub const FILE_UNAVAILABLE: &str = "file.unavailable";
    pub const FILE_UNSAFE: &str = "file.unsafe";
    pub const ATTACHMENT_TOO_LARGE: &str = "attachment.too_large";
    pub const IMAGES_UNSUPPORTED: &str = "attachment.images_unsupported";
    pub const TURN_IMAGES_UNSUPPORTED: &str = "attachment.images_unsupported_by_turn";
    pub const UPDATER_UNAVAILABLE: &str = "updater.unavailable";
    pub const UPDATER_CONFIRM_REQUIRED: &str = "updater.confirmation_required";
}

/// Stable domain error returned across the RelayCore interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CoreError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl CoreError {
    pub(crate) fn fork_uncertain() -> Self {
        Self::new(
            codes::FORK_UNCERTAIN,
            "Codex may have created a fork. Check before retrying.",
        )
    }

    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        if !detail.trim().is_empty() {
            self.detail = Some(detail);
        }
        self
    }

    pub fn not_found(entity: &str, id: impl std::fmt::Display) -> Self {
        Self::new(
            codes::SESSION_NOT_FOUND,
            format!("{entity} {id} was not found"),
        )
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_REQUEST, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(codes::STORE_ERROR, message)
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CoreError {}

impl From<rusqlite::Error> for CoreError {
    fn from(value: rusqlite::Error) -> Self {
        Self::new(codes::STORE_ERROR, "Local Relay storage failed").with_detail(value.to_string())
    }
}

impl From<std::io::Error> for CoreError {
    fn from(value: std::io::Error) -> Self {
        Self::new(codes::IO_ERROR, "Local file operation failed").with_detail(value.to_string())
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(value: serde_json::Error) -> Self {
        Self::new(codes::CODEX_PROTOCOL_ERROR, "Invalid JSON payload")
            .with_detail(value.to_string())
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
