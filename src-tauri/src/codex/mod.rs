use async_trait::async_trait;

use crate::core::errors::CoreResult;
use crate::core::model::{CollaborationModeInfo, FileSearchResult, ModelInfo, ThreadMetadata};

mod acknowledgement;
pub mod engine;
mod history;
pub mod inspection;
pub mod mapping;
pub mod presets;
pub mod process;
pub mod protocol;
pub mod resolver;
pub mod transport;

pub use engine::ProcessCodexEngine;
pub(crate) use history::ForkTurn;
pub use process::CodexLaunch;

/// Internal seam used by Relay's catalog layer to perform short-lived Codex work.
///
/// The production adapter starts `codex app-server` processes. Integration tests use a
/// scripted fake app-server process through the same JSON-RPC transport.
#[async_trait]
pub trait CodexCatalog: Send + Sync {
    async fn read_thread_metadata(&self, thread_id: &str) -> CoreResult<ThreadMetadata>;
    async fn list_thread_metadata(&self, thread_ids: &[String]) -> CoreResult<Vec<ThreadMetadata>>;
    async fn list_models(&self) -> CoreResult<Vec<ModelInfo>>;
    async fn list_collaboration_modes(&self) -> CoreResult<Vec<CollaborationModeInfo>>;
    async fn fuzzy_file_search(
        &self,
        cwd: &str,
        roots: &[String],
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>>;
    async fn archive_thread(&self, thread_id: &str) -> CoreResult<()>;
    async fn unarchive_thread(&self, thread_id: &str) -> CoreResult<()>;
    async fn delete_thread(&self, thread_id: &str) -> CoreResult<()>;
}
