use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use parking_lot::RwLock;
use serde_json::{Value, json};

use crate::core::directories::{is_same_path, path_key};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{
    CodexDefaults, CodexProbe, CodexProbeStatus, CollaborationModeInfo, FileSearchResult,
    ModelInfo, ThreadMetadata,
};

use super::CodexCatalog;
use super::mapping;
use super::process::CodexLaunch;
use super::protocol::{
    CollaborationModeListResponse, FuzzyFileSearchParams, FuzzyFileSearchResponse, ModelListParams,
    ModelListResponse, SandboxMode, ThreadForkBoundary, ThreadForkParams, ThreadForkResponse,
    ThreadGoalSetParams, ThreadIdParams, ThreadListParams, ThreadListResponse, ThreadNameSetParams,
    ThreadReadParams, ThreadReadResponse,
};
use super::resolver;
use super::transport::{RequestFailure, Transport, TransportConfig};

const CATALOG_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const HISTORY_TIMEOUT: Duration = Duration::from_secs(120);
const THREAD_LIST_CHUNK: usize = 100;

/// Initialization and version checks can be cancelled without creating a
/// child. Once send starts, cancellation can lose a successful response.
pub(crate) struct PreparedFork {
    transport: Transport,
    params: Value,
}

impl PreparedFork {
    pub(crate) async fn send(self) -> CoreResult<ThreadForkResponse> {
        let result = self
            .transport
            .request_with_outcome("thread/fork", self.params, Some(CATALOG_TIMEOUT))
            .await;
        self.transport.close().await;
        match result {
            Ok(value) => serde_json::from_value(value).map_err(|_| CoreError::fork_uncertain()),
            Err(RequestFailure::Uncertain(error)) => {
                Err(CoreError::fork_uncertain().with_detail(error.to_string()))
            }
            Err(RequestFailure::Rejected(error)) if error.code == codes::CODEX_PROTOCOL_ERROR => {
                Err(CoreError::new(
                    codes::FORK_UNSUPPORTED,
                    "Codex rejected the fork parameters",
                )
                .with_detail(error.to_string()))
            }
            Err(RequestFailure::Rejected(error)) => Err(error),
        }
    }
}

#[derive(Default)]
pub struct ProcessCodexEngine {
    custom_path: RwLock<Option<String>>,
    codex_home: Option<String>,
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
            codex_home: None,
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

    /// Pin every child to the home that owns the open catalog, including
    /// probes and short-lived queries whose working directory can vary.
    pub(crate) fn with_codex_home(mut self, home: String) -> Self {
        self.codex_home = Some(home);
        self
    }

    async fn resolve(&self) -> CoreResult<resolver::ResolvedExecutable> {
        if let Some(path) = &self.codex_home
            && !crate::core::directories::directory_available(path)
        {
            return Err(
                CoreError::new(codes::CODEX_HOME_INVALID, "CODEX_HOME is unavailable")
                    .with_detail(path),
            );
        }
        let mut executable = resolver::resolve_for_launch(self.custom_path().as_deref()).await?;
        executable.codex_home = self.codex_home.clone();
        Ok(executable)
    }

    pub async fn probe(&self) -> CodexProbe {
        if let Some(probe) = &self.probe_override {
            return probe.clone();
        }
        let executable = match self.resolve().await {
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
        resolver::probe_resolved(&executable).await
    }

    pub async fn spawn_app_server(&self, cwd: Option<PathBuf>) -> CoreResult<Transport> {
        if let Some(override_launch) = &self.launch_override {
            let mut launch = override_launch.clone();
            if let Some(home) = &self.codex_home {
                launch = launch.with_env("CODEX_HOME", home);
            }
            if cwd.is_some() {
                launch.cwd = cwd;
            }
            return Transport::spawn(TransportConfig {
                launch,
                stderr_log: None,
            })
            .await;
        }

        let executable = self.resolve().await?;
        let launch = executable.app_server(cwd);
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
        let transport = self.spawn_initialized(Some(PathBuf::from(cwd))).await?;
        let result = Self::read_defaults_from(&transport, cwd).await;
        transport.close().await;
        result
    }

    pub(crate) async fn read_defaults_from(
        transport: &Transport,
        cwd: &str,
    ) -> CoreResult<CodexDefaults> {
        // Use the same project and executable as thread/start. The full config can
        // contain unrelated private settings and must never reach the WebView.
        let response = transport
            .request_value(
                "config/read",
                json!({ "cwd": cwd, "includeLayers": false }),
                Some(CATALOG_TIMEOUT),
            )
            .await?;
        Ok(mapping::map_defaults(&response["config"]))
    }

    pub(crate) async fn prepare_fork(
        &self,
        thread_id: &str,
        cwd: &str,
        roots: &[String],
        sandbox: Option<SandboxMode>,
        boundary: Option<ThreadForkBoundary>,
    ) -> CoreResult<PreparedFork> {
        let transport = self.spawn_app_server(Some(PathBuf::from(cwd))).await?;
        // Older servers can silently ignore unknown fields. Check the actual
        // fork process before relying on its Goal deferral or turn boundaries.
        let hello = transport.initialize().await?;
        let version = hello["userAgent"]
            .as_str()
            // The product can contain spaces, e.g. "Codex Desktop/0.179.0".
            .and_then(|ua| ua.split_once('/'))
            .and_then(|(_, suffix)| suffix.split_whitespace().next())
            .and_then(resolver::parse_version);
        if version
            .is_none_or(|v| !resolver::version_at_least(&v, crate::core::model::MIN_CODEX_VERSION))
        {
            return Err(CoreError::new(
                codes::FORK_UNSUPPORTED,
                "This Codex version cannot guarantee an idle fork at the requested boundary",
            ));
        }
        Ok(PreparedFork {
            transport,
            params: serde_json::to_value(ThreadForkParams {
                thread_id: thread_id.to_string(),
                boundary,
                defer_goal_continuation: true,
                cwd: Some(cwd.to_string()),
                runtime_workspace_roots: Some(roots.to_vec()),
                sandbox,
                exclude_turns: Some(true),
            })?,
        })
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

/// Codex reports `fuzzyFileSearch` paths relative to each requested root.
/// Resolve them against the requested roots, reject results outside them and
/// collapse duplicate hits from overlapping roots into one unambiguous target.
fn normalize_file_search_results(
    raw: Vec<super::protocol::FuzzyFileSearchResult>,
    roots: &[String],
) -> Vec<FileSearchResult> {
    let mut results: Vec<FileSearchResult> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for result in raw {
        let Some(root) = matching_root(&result, roots) else {
            continue;
        };
        let Some(relative) = relative_path(&result.path, &root) else {
            continue;
        };
        let absolute = Path::new(&root).join(&relative);
        let Some(absolute_path) = absolute.to_str().map(str::to_owned) else {
            continue;
        };
        let key = path_key(&absolute_path).into_owned();
        let display_path = if std::path::MAIN_SEPARATOR == '\\' {
            relative.to_string_lossy().replace('\\', "/")
        } else {
            relative.to_string_lossy().into_owned()
        };
        let file_name = if result.file_name.trim().is_empty() {
            Path::new(&relative)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_string()
        } else {
            result.file_name.clone()
        };
        if let Some(&index) = seen.get(&key) {
            // Overlapping roots can report the same file twice. Keep the
            // most specific root so the displayed folder is useful.
            if root.len() > results[index].root.len() {
                let mut mapped =
                    mapping::map_file_search_result(result, root, display_path, absolute_path);
                mapped.file_name = file_name;
                results[index] = mapped;
            }
            continue;
        }
        seen.insert(key, results.len());
        let mut mapped = mapping::map_file_search_result(result, root, display_path, absolute_path);
        mapped.file_name = file_name;
        results.push(mapped);
    }
    results
}

fn matching_root(
    result: &super::protocol::FuzzyFileSearchResult,
    roots: &[String],
) -> Option<String> {
    if !result.root.is_empty()
        && let Some(root) = roots.iter().find(|root| is_same_path(root, &result.root))
    {
        return Some(root.clone());
    }
    let raw = Path::new(&result.path);
    if raw.is_absolute() {
        return roots
            .iter()
            .find(|root| raw.starts_with(Path::new(root.as_str())))
            .cloned();
    }
    None
}

fn relative_path(raw: &str, root: &str) -> Option<PathBuf> {
    let raw = Path::new(raw);
    let relative = if raw.is_absolute() {
        raw.strip_prefix(Path::new(root)).ok()?.to_path_buf()
    } else {
        raw.to_path_buf()
    };
    let mut cleaned = PathBuf::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => cleaned.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!cleaned.as_os_str().is_empty()).then_some(cleaned)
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

pub(crate) async fn indexed_threads(
    transport: &Transport,
    ids: &[String],
    archived: bool,
    timeout: Duration,
) -> CoreResult<ThreadListResponse> {
    transport
        .request(
            "thread/list",
            serde_json::to_value(ThreadListParams {
                included_thread_ids: Some(ids.to_vec()),
                archived: Some(archived),
                use_state_db_only: Some(true),
                limit: Some(ids.len() as u32),
            })?,
            Some(timeout),
        )
        .await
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
                    let response =
                        indexed_threads(&transport, chunk, archived, CATALOG_TIMEOUT).await?;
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

    async fn fuzzy_file_search(
        &self,
        cwd: &str,
        roots: &[String],
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>> {
        if roots.is_empty() {
            return Ok(Vec::new());
        }
        let value = self
            .request_one_shot(
                Some(PathBuf::from(cwd)),
                "fuzzyFileSearch",
                serde_json::to_value(FuzzyFileSearchParams {
                    query: query.to_string(),
                    roots: roots.to_vec(),
                })?,
                Some(Duration::from_secs(10)),
            )
            .await?;
        let response: FuzzyFileSearchResponse = serde_json::from_value(value)?;
        Ok(normalize_file_search_results(response.files, roots))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::protocol::FuzzyFileSearchResult;

    fn raw(root: &str, path: &str, file_name: &str) -> FuzzyFileSearchResult {
        FuzzyFileSearchResult {
            file_name: file_name.to_string(),
            path: path.to_string(),
            root: root.to_string(),
            match_type: "file".to_string(),
            score: 10,
            indices: None,
        }
    }

    #[test]
    fn keeps_relative_paths_under_their_own_roots_and_resolves_absolute_paths() {
        let work = tempfile::tempdir().unwrap();
        let report = work.path().join("report");
        let research = work.path().join("research");
        let document = research.join("子目录").join("报告 2026.md");
        let roots = vec![report.display().to_string(), research.display().to_string()];
        let results = normalize_file_search_results(
            vec![
                raw(&roots[0], "same.md", "same.md"),
                raw(&roots[1], "same.md", "same.md"),
                raw(&roots[1], document.to_str().unwrap(), ""),
                raw(&roots[1], "../outside.md", "outside.md"),
                raw(
                    work.path().join("other").to_str().unwrap(),
                    "same.md",
                    "same.md",
                ),
            ],
            &roots,
        );
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].root, roots[0]);
        assert_eq!(results[0].path, "same.md");
        assert_eq!(Path::new(&results[0].absolute_path), report.join("same.md"));
        assert_eq!(results[1].root, roots[1]);
        assert_eq!(
            Path::new(&results[1].absolute_path),
            research.join("same.md")
        );
        assert_eq!(results[2].path, "子目录/报告 2026.md");
        assert_eq!(results[2].file_name, "报告 2026.md");
        assert_eq!(Path::new(&results[2].absolute_path), document);
    }

    #[test]
    fn collapses_nested_duplicate_hits_to_the_most_specific_root() {
        let work = tempfile::tempdir().unwrap();
        let sub = work.path().join("sub");
        let roots = vec![work.path().display().to_string(), sub.display().to_string()];
        let results = normalize_file_search_results(
            vec![
                raw(&roots[0], "sub/same.md", "same.md"),
                raw(&roots[1], "same.md", "same.md"),
            ],
            &roots,
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].root, roots[1]);
        assert_eq!(results[0].path, "same.md");
        assert_eq!(Path::new(&results[0].absolute_path), sub.join("same.md"));
    }
}
