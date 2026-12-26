use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{
    CodexDefaults, CodexProbe, CodexProbeStatus, CollaborationModeInfo, FileSearchResult,
    ModelInfo, ThreadMetadata, TimelineItem,
};

use super::CodexCatalog;
use super::mapping;
use super::process::CodexLaunch;
use super::protocol::{
    CollaborationModeListResponse, FuzzyFileSearchParams, FuzzyFileSearchResponse, ModelListParams,
    ModelListResponse, SandboxMode, ThreadForkParams, ThreadForkResponse, ThreadGoalSetParams,
    ThreadIdParams, ThreadListParams, ThreadListResponse, ThreadNameSetParams, ThreadReadParams,
    ThreadReadResponse,
};
use super::resolver;
use super::transport::{Transport, TransportConfig};

const CATALOG_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const HISTORY_TIMEOUT: Duration = Duration::from_secs(120);
const THREAD_LIST_CHUNK: usize = 100;

#[derive(Default)]
pub struct ProcessCodexEngine {
    custom_path: RwLock<Option<String>>,
    launch_override: Option<CodexLaunch>,
    probe_override: Option<CodexProbe>,
    stderr_log: Option<PathBuf>,
}

impl ProcessCodexEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_stderr_log(mut self, path: PathBuf) -> Self {
        self.stderr_log = Some(path);
        self
    }

    /// Test seam: runs the same JSON-RPC transport against a scripted fake app-server.
    pub fn with_test_launch(launch: CodexLaunch, probe: Option<CodexProbe>) -> Self {
        Self {
            custom_path: RwLock::new(None),
            launch_override: Some(launch),
            probe_override: probe,
            stderr_log: None,
        }
    }

    pub fn set_custom_path(&self, path: Option<String>) {
        *self.custom_path.write() = path.filter(|value| !value.trim().is_empty());
    }

    pub fn custom_path(&self) -> Option<String> {
        self.custom_path.read().clone()
    }

    pub async fn probe(&self) -> CodexProbe {
        if let Some(probe) = &self.probe_override {
            return probe.clone();
        }
        let executable = match resolver::resolve_executable(self.custom_path().as_deref()).await {
            Ok(executable) => executable,
            Err(error) => {
                let status = if error.code == codes::CODEX_MISSING {
                    CodexProbeStatus::Missing
                } else {
                    CodexProbeStatus::Error
                };
                return CodexProbe::failed(
                    status,
                    self.custom_path(),
                    None,
                    None,
                    error.to_string(),
                );
            }
        };
        resolver::probe_executable(&executable).await
    }

    pub async fn spawn_app_server(&self, cwd: Option<PathBuf>) -> CoreResult<Transport> {
        if let Some(override_launch) = &self.launch_override {
            let mut launch = override_launch.clone();
            if cwd.is_some() {
                launch.cwd = cwd;
            }
            return Transport::spawn(TransportConfig {
                launch,
                stderr_log: None,
            })
            .await;
        }

        let executable = resolver::resolve_executable(self.custom_path().as_deref()).await?;
        let launch = CodexLaunch::app_server(executable, cwd);
        Transport::spawn(TransportConfig {
            launch,
            stderr_log: self.stderr_log.clone(),
        })
        .await
    }

    pub async fn spawn_initialized(&self, cwd: Option<PathBuf>) -> CoreResult<Transport> {
        let transport = self.spawn_app_server(cwd).await?;
        if let Err(error) = transport.initialize().await {
            let _ = transport.close().await;
            return Err(error);
        }
        Ok(transport)
    }

    pub(crate) async fn read_defaults(&self, cwd: &str) -> CoreResult<CodexDefaults> {
        // Use the same project and executable as thread/start. The full config can
        // contain unrelated private settings and must never reach the WebView.
        let response = self
            .request_one_shot(
                Some(PathBuf::from(cwd)),
                "config/read",
                json!({ "cwd": cwd, "includeLayers": false }),
                Some(CATALOG_TIMEOUT),
            )
            .await?;
        Ok(mapping::map_defaults(&response["config"]))
    }

    pub async fn fork_thread(
        &self,
        thread_id: &str,
        cwd: &str,
        sandbox: Option<SandboxMode>,
    ) -> CoreResult<ThreadForkResponse> {
        let transport = self.spawn_initialized(Some(PathBuf::from(cwd))).await?;
        let result = transport
            .request::<ThreadForkResponse>(
                "thread/fork",
                serde_json::to_value(ThreadForkParams {
                    thread_id: thread_id.to_string(),
                    cwd: Some(cwd.to_string()),
                    sandbox,
                    // The new runtime immediately performs the authoritative read.
                    exclude_turns: Some(true),
                })?,
                Some(CATALOG_TIMEOUT),
            )
            .await;
        let _ = transport.close().await;
        result
    }

    /// Archived history never needs a live runtime, even when the thread is empty.
    pub(crate) async fn read_history(&self, thread_id: &str) -> CoreResult<Vec<TimelineItem>> {
        let value = self
            .request_one_shot(
                None,
                "thread/read",
                serde_json::to_value(ThreadReadParams {
                    thread_id: thread_id.to_string(),
                    include_turns: Some(true),
                })?,
                Some(HISTORY_TIMEOUT),
            )
            .await?;
        let response: ThreadReadResponse = serde_json::from_value(value)?;
        Ok(mapping::map_history(&response.thread))
    }

    async fn request_one_shot(
        &self,
        cwd: Option<PathBuf>,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> CoreResult<Value> {
        let transport = self.spawn_initialized(cwd).await?;
        let result = transport.request_value(method, params, timeout).await;
        let _ = transport.close().await;
        result
    }
}

/// Lists the models on a running app-server.
pub(crate) async fn request_models(
    transport: &Transport,
    include_hidden: bool,
) -> CoreResult<Vec<ModelInfo>> {
    let mut models = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..50 {
        let response: ModelListResponse = transport
            .request(
                "model/list",
                serde_json::to_value(ModelListParams {
                    include_hidden: Some(include_hidden),
                    cursor: cursor.clone(),
                    limit: Some(100),
                })?,
                Some(CATALOG_TIMEOUT),
            )
            .await?;
        models.extend(response.data.into_iter().map(mapping::map_model));
        match response.next_cursor {
            Some(next) if !next.is_empty() => cursor = Some(next),
            _ => break,
        }
    }
    Ok(models)
}

#[async_trait]
impl CodexCatalog for ProcessCodexEngine {
    async fn read_thread_metadata(&self, thread_id: &str) -> CoreResult<ThreadMetadata> {
        let value = self
            .request_one_shot(
                None,
                "thread/read",
                serde_json::to_value(ThreadReadParams {
                    thread_id: thread_id.to_string(),
                    include_turns: Some(false),
                })?,
                Some(CATALOG_TIMEOUT),
            )
            .await?;
        let response: ThreadReadResponse = serde_json::from_value(value)?;
        if response.thread.id != thread_id {
            return Err(CoreError::new(
                codes::CODEX_PROTOCOL_ERROR,
                "Unexpected thread id",
            ));
        }
        Ok(mapping::map_thread_metadata(&response.thread, None))
    }

    async fn list_thread_metadata(&self, thread_ids: &[String]) -> CoreResult<Vec<ThreadMetadata>> {
        if thread_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for id in thread_ids {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let transport = self.spawn_initialized(None).await?;
        let result = async {
            let mut metadata: HashMap<String, ThreadMetadata> = HashMap::new();
            for chunk in ids.chunks(THREAD_LIST_CHUNK) {
                for archived in [false, true] {
                    let response: ThreadListResponse = transport
                        .request(
                            "thread/list",
                            serde_json::to_value(ThreadListParams {
                                included_thread_ids: Some(chunk.to_vec()),
                                archived: Some(archived),
                                use_state_db_only: Some(true),
                                limit: Some(chunk.len() as u32),
                            })?,
                            Some(CATALOG_TIMEOUT),
                        )
                        .await?;
                    for thread in response.data {
                        if chunk.iter().any(|id| id == &thread.id) {
                            metadata.insert(
                                thread.id.clone(),
                                mapping::map_thread_metadata(&thread, Some(archived)),
                            );
                        }
                    }
                }
            }
            let mut ordered = Vec::new();
            for id in ids {
                if let Some(item) = metadata.remove(&id) {
                    ordered.push(item);
                }
            }
            Ok::<_, CoreError>(ordered)
        }
        .await;
        let _ = transport.close().await;
        result
    }

    async fn list_models(&self) -> CoreResult<Vec<ModelInfo>> {
        let transport = self.spawn_initialized(None).await?;
        let result = request_models(&transport, false).await;
        let _ = transport.close().await;
        result
    }

    async fn list_collaboration_modes(&self) -> CoreResult<Vec<CollaborationModeInfo>> {
        let value = self
            .request_one_shot(
                None,
                "collaborationMode/list",
                json!({}),
                Some(CATALOG_TIMEOUT),
            )
            .await?;
        let response: CollaborationModeListResponse = serde_json::from_value(value)?;
        Ok(response
            .data
            .into_iter()
            .map(mapping::map_collaboration_mode)
            .collect())
    }

    async fn fuzzy_file_search(&self, cwd: &str, query: &str) -> CoreResult<Vec<FileSearchResult>> {
        let value = self
            .request_one_shot(
                Some(PathBuf::from(cwd)),
                "fuzzyFileSearch",
                serde_json::to_value(FuzzyFileSearchParams {
                    query: query.to_string(),
                    roots: vec![cwd.to_string()],
                })?,
                Some(Duration::from_secs(10)),
            )
            .await?;
        let response: FuzzyFileSearchResponse = serde_json::from_value(value)?;
        Ok(response
            .files
            .into_iter()
            .map(mapping::map_file_search_result)
            .collect())
    }

    async fn archive_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.request_one_shot(
            None,
            "thread/archive",
            serde_json::to_value(ThreadIdParams {
                thread_id: thread_id.to_string(),
            })?,
            Some(CATALOG_TIMEOUT),
        )
        .await
        .map(|_| ())
    }

    async fn unarchive_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.request_one_shot(
            None,
            "thread/unarchive",
            serde_json::to_value(ThreadIdParams {
                thread_id: thread_id.to_string(),
            })?,
            Some(CATALOG_TIMEOUT),
        )
        .await
        .map(|_| ())
    }

    async fn delete_thread(&self, thread_id: &str) -> CoreResult<()> {
        self.request_one_shot(
            None,
            "thread/delete",
            serde_json::to_value(ThreadIdParams {
                thread_id: thread_id.to_string(),
            })?,
            Some(CATALOG_TIMEOUT),
        )
        .await
        .map(|_| ())
    }
}

impl ProcessCodexEngine {
    pub async fn rename_thread(&self, thread_id: &str, name: &str) -> CoreResult<()> {
        self.request_one_shot(
            None,
            "thread/name/set",
            serde_json::to_value(ThreadNameSetParams {
                thread_id: thread_id.to_string(),
                name: name.to_string(),
            })?,
            Some(CATALOG_TIMEOUT),
        )
        .await
        .map(|_| ())
    }
}

pub fn goal_set_params(thread_id: &str, objective: &str) -> ThreadGoalSetParams {
    ThreadGoalSetParams {
        thread_id: thread_id.to_string(),
        origin: Some("user".to_string()),
        objective: Some(objective.to_string()),
        status: None,
        token_budget: None,
    }
}
