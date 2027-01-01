mod common;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use parking_lot::Mutex;
use tempfile::tempdir;

use common::message;
use relay_lib::codex::CodexCatalog;
use relay_lib::core::catalog::CatalogService;
use relay_lib::core::errors::{CoreError, CoreResult, codes};
use relay_lib::core::events::{CoreEvent, CoreEventSink};
use relay_lib::core::model::{
    AppSettings, ApprovalPreset, Attachment, CollaborationModeInfo, ConversationTarget, DraftInput,
    FileSearchResult, Language, ModelInfo, Project, ProjectAddResult, Session, SessionScope,
    SettingsUpdate, Theme, ThreadMetadata, ThreadOptions,
};
use relay_lib::store::Store;

#[derive(Default)]
struct FakeCodexState {
    metadata: HashMap<String, ThreadMetadata>,
    archived: HashSet<String>,
    models: Vec<ModelInfo>,
    modes: Vec<CollaborationModeInfo>,
    files: Vec<FileSearchResult>,
    archive_calls: Vec<String>,
    unarchive_calls: Vec<String>,
    delete_calls: Vec<String>,
    file_search_calls: Vec<(String, Vec<String>, String)>,
    fail_archive: bool,
    fail_unarchive: bool,
    fail_delete: bool,
    fail_read: bool,
}

#[derive(Default)]
struct FakeCodex {
    state: Mutex<FakeCodexState>,
}

impl FakeCodex {
    fn add_thread(&self, id: &str, title: Option<&str>, preview: &str, updated_at: i64) {
        self.state.lock().metadata.insert(
            id.to_string(),
            ThreadMetadata {
                id: id.to_string(),
                title: title.map(str::to_string),
                preview: preview.to_string(),
                cwd: "/tmp/project".to_string(),
                model: Some("gpt-5-codex".to_string()),
                reasoning_effort: Some("medium".to_string()),
                created_at: updated_at - 1_000,
                updated_at,
                parent_thread_id: None,
                forked_from_id: None,
                agent_nickname: None,
                agent_role: None,
                status: "idle".to_string(),
                archived: Some(false),
            },
        );
    }

    fn seed_models(&self) {
        self.state.lock().models = vec![ModelInfo {
            id: "model-1".to_string(),
            model: "gpt-5-codex".to_string(),
            display_name: "GPT-5 Codex".to_string(),
            description: "Test model".to_string(),
            default_reasoning_effort: "medium".to_string(),
            supported_reasoning_efforts: Vec::new(),
            is_default: true,
            hidden: false,
            supports_images: true,
        }];
    }

    fn seed_modes(&self) {
        self.state.lock().modes = vec![CollaborationModeInfo {
            name: "Plan".to_string(),
            mode: Some("plan".to_string()),
            model: None,
            reasoning_effort: None,
        }];
    }

    fn seed_file(&self, name: &str) {
        self.state.lock().files = vec![FileSearchResult {
            path: name.to_string(),
            absolute_path: format!("/tmp/project/{name}"),
            file_name: name.to_string(),
            root: "/tmp/project".to_string(),
            match_type: "file".to_string(),
            score: 42,
            indices: Some(vec![0, 1]),
        }];
    }
}

#[async_trait]
impl CodexCatalog for FakeCodex {
    async fn read_thread_metadata(&self, id: &str) -> CoreResult<ThreadMetadata> {
        let state = self.state.lock();
        if state.fail_read {
            return Err(CoreError::new(codes::CODEX_UNAVAILABLE, "read failed"));
        }
        state
            .metadata
            .get(id)
            .cloned()
            .ok_or_else(|| CoreError::new(codes::SESSION_MISSING, "missing"))
    }

    async fn list_thread_metadata(&self, thread_ids: &[String]) -> CoreResult<Vec<ThreadMetadata>> {
        let state = self.state.lock();
        let mut result = Vec::new();
        for id in thread_ids {
            if let Some(metadata) = state.metadata.get(id) {
                let mut metadata = metadata.clone();
                metadata.archived = Some(state.archived.contains(id));
                result.push(metadata);
            }
        }
        Ok(result)
    }

    async fn list_models(&self) -> CoreResult<Vec<ModelInfo>> {
        Ok(self.state.lock().models.clone())
    }

    async fn list_collaboration_modes(&self) -> CoreResult<Vec<CollaborationModeInfo>> {
        Ok(self.state.lock().modes.clone())
    }

    async fn fuzzy_file_search(
        &self,
        cwd: &str,
        roots: &[String],
        query: &str,
    ) -> CoreResult<Vec<FileSearchResult>> {
        self.state.lock().file_search_calls.push((
            cwd.to_string(),
            roots.to_vec(),
            query.to_string(),
        ));
        Ok(self.state.lock().files.clone())
    }

    async fn archive_thread(&self, thread_id: &str) -> CoreResult<()> {
        let mut state = self.state.lock();
        state.archive_calls.push(thread_id.to_string());
        if state.fail_archive {
            return Err(CoreError::new(codes::CODEX_UNAVAILABLE, "archive failed"));
        }
        state.archived.insert(thread_id.to_string());
        Ok(())
    }

    async fn unarchive_thread(&self, thread_id: &str) -> CoreResult<()> {
        let mut state = self.state.lock();
        state.unarchive_calls.push(thread_id.to_string());
        if state.fail_unarchive {
            return Err(CoreError::new(codes::CODEX_UNAVAILABLE, "unarchive failed"));
        }
        state.archived.remove(thread_id);
        Ok(())
    }

    async fn delete_thread(&self, thread_id: &str) -> CoreResult<()> {
        let mut state = self.state.lock();
        state.delete_calls.push(thread_id.to_string());
        if state.fail_delete {
            return Err(CoreError::new(codes::CODEX_UNAVAILABLE, "delete failed"));
        }
        state.metadata.remove(thread_id);
        state.archived.remove(thread_id);
        Ok(())
    }
}

#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<CoreEvent>>,
}

impl RecordingSink {
    fn changed_project(&self, id: i64) -> bool {
        self.events.lock().iter().any(
            |event| matches!(event, CoreEvent::SessionsChanged { scope: SessionScope::Project{project_id} } if *project_id == id),
        )
    }
}

fn seed_session(store: &Store, project_id: i64, thread_id: &str) -> Session {
    let location = store
        .resolve_target(&ConversationTarget::project(project_id))
        .unwrap()
        .unwrap();
    let session = Session::new(thread_id.into(), &location, ThreadOptions::default(), 1);
    store.insert_session(&session).unwrap();
    session
}

impl CoreEventSink for RecordingSink {
    fn emit(&self, event: CoreEvent) {
        self.events.lock().push(event);
    }
}

fn new_service(
    store: Arc<Store>,
    codex: Arc<FakeCodex>,
    sink: Arc<RecordingSink>,
) -> CatalogService {
    CatalogService::new(store, codex, sink)
}

fn add_project(service: &CatalogService, path: &Path, name: &str) -> Project {
    let ProjectAddResult::Added { project } = service
        .projects_add(path.to_str().expect("utf-8 path"), Some(name), None)
        .expect("project should be added")
    else {
        panic!("unexpected restore choice")
    };
    project
}

fn attachment(name: &str) -> Attachment {
    Attachment {
        id: format!("id-{name}"),
        path: format!("/tmp/{name}"),
        name: Some(name.to_string()),
        mime_type: Some("image/png".to_string()),
    }
}

#[tokio::test]
async fn projects_remove_hides_sessions_and_readd_restores_them() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("alpha");
    fs::create_dir(&project_dir).unwrap();
    let db_path = temp.path().join("relay.sqlite");

    let store = Arc::new(Store::open(&db_path).unwrap());
    assert_eq!(store.schema_version().unwrap(), 6);
    let codex = Arc::new(FakeCodex::default());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex.clone(), sink.clone());

    let project = add_project(&service, &project_dir, "Alpha");
    assert_eq!(project.display_name, "Alpha");
    assert!(Path::new(&project.primary_folder().unwrap().path).is_absolute());

    let duplicate = store
        .add_project_folder(project.id, project_dir.join(".").to_str().unwrap())
        .unwrap_err();
    assert_eq!(duplicate.code, codes::PROJECT_ALREADY_EXISTS);

    let session = seed_session(&store, project.id, "thread-1");
    codex.add_thread("thread-1", Some("First"), "preview", 2_000);
    service
        .draft_save(
            &ConversationTarget::project(project.id),
            DraftInput {
                attachments: vec![attachment("paste.png")],
                ..message("draft text")
            },
        )
        .unwrap();
    store
        .enqueue_message(
            &session.thread_id,
            "queued",
            &[attachment("queued.png")],
            &[],
            1,
        )
        .unwrap();

    service.projects_remove(project.id).unwrap();
    assert!(service.projects_list().unwrap().is_empty());
    let hidden_error = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
            &HashMap::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(hidden_error.code, codes::PROJECT_NOT_FOUND);
    assert!(store.get_session("thread-1").unwrap().is_some());

    let restored = add_project(&service, &project_dir, "Alpha Restored");
    assert_eq!(restored.id, project.id);
    assert_eq!(restored.display_name, "Alpha Restored");

    let summaries = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
            &HashMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].title, "First");

    let draft = service
        .draft_get(&ConversationTarget::project(project.id))
        .unwrap()
        .unwrap();
    assert_eq!(draft.input.text, "draft text");
    assert_eq!(draft.input.attachments.len(), 1);
    assert_eq!(store.list_queue("thread-1").unwrap().len(), 1);

    drop(service);
    drop(codex);
    drop(store);

    let reopened = Store::open(&db_path).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), 6);
    assert_eq!(reopened.list_projects().unwrap().len(), 1);
    assert_eq!(reopened.list_queue("thread-1").unwrap().len(), 1);
    assert_eq!(
        reopened
            .get_draft(&ConversationTarget::project(project.id))
            .unwrap()
            .unwrap()
            .input
            .text,
        "draft text"
    );
}

#[tokio::test]
async fn sessions_only_include_relay_roots_and_track_missing_threads() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("project");
    fs::create_dir(&project_dir).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex.clone(), sink.clone());
    let project = add_project(&service, &project_dir, "Project");
    let base_time = 1_900_000_000_000_i64;

    seed_session(&store, project.id, "relay-1");
    seed_session(&store, project.id, "relay-2");
    let archived = seed_session(&store, project.id, "relay-archived");
    store
        .set_session_archived(&archived.thread_id, Some(1_000))
        .unwrap();

    codex.add_thread(
        "relay-1",
        None,
        "\n  First preview line\nSecond line",
        base_time + 3_000,
    );
    codex.add_thread(
        "relay-archived",
        Some("Old"),
        "archived preview",
        base_time + 4_000,
    );
    codex.add_thread(
        "codex-only",
        Some("Not Relay"),
        "should never appear",
        base_time + 9_000,
    );

    let active = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
            &HashMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(active.len(), 2);
    assert_eq!(active[0].session.thread_id, "relay-1");
    assert_eq!(active[0].title, "First preview line");
    assert_eq!(active[1].session.thread_id, "relay-2");
    assert!(active[1].session.missing);
    assert_eq!(active[1].title, "");
    assert!(store.get_session("relay-2").unwrap().unwrap().missing);
    assert!(store.get_session("codex-only").unwrap().is_none());

    codex.add_thread(
        "relay-2",
        Some("Recovered"),
        "back again",
        base_time + 5_000,
    );
    let active = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
            &HashMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(active.len(), 2);
    // Newer Codex metadata alone must not move the recovered row.
    assert_eq!(active[1].session.thread_id, "relay-2");
    assert_eq!(active[1].title, "Recovered");
    assert!(!active[1].session.missing);

    let with_archived = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            true,
            &HashMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(with_archived.len(), 3);
    assert!(
        with_archived
            .iter()
            .any(|summary| summary.session.thread_id == "relay-archived" && summary.title == "Old")
    );
    assert!(sink.changed_project(project.id));
}

#[tokio::test]
async fn archive_sync_retries_only_pending_local_operations() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("project");
    fs::create_dir(&project_dir).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex.clone(), sink);
    let project = add_project(&service, &project_dir, "Project");
    seed_session(&store, project.id, "thread-1");
    codex.add_thread("thread-1", Some("Thread"), "", 1_000);

    codex.state.lock().fail_archive = true;
    let archived = service.thread_archive("thread-1").await.unwrap();
    assert!(archived.archived_at.is_some());
    assert!(archived.codex_archive_pending);
    assert_eq!(codex.state.lock().archive_calls.len(), 1);
    assert!(!codex.state.lock().archived.contains("thread-1"));

    codex.state.lock().fail_archive = false;
    let converged = service.reconcile_archive("thread-1").await.unwrap();
    assert!(!converged.codex_archive_pending);
    assert!(codex.state.lock().archived.contains("thread-1"));
    assert_eq!(codex.state.lock().archive_calls.len(), 2);

    codex.state.lock().archived.remove("thread-1");
    let restored = service.reconcile_archive("thread-1").await.unwrap();
    assert!(!restored.is_archived());
    assert!(!restored.codex_archive_pending);
    assert_eq!(codex.state.lock().archive_calls.len(), 2);

    service.thread_archive("thread-1").await.unwrap();
    codex.state.lock().fail_unarchive = true;
    let unarchived = service.thread_unarchive("thread-1").await.unwrap();
    assert!(unarchived.archived_at.is_none());
    assert!(unarchived.codex_archive_pending);
    assert!(codex.state.lock().archived.contains("thread-1"));

    codex.state.lock().fail_unarchive = false;
    let pending_errors = service.reconcile_archives_on_startup().await;
    assert!(pending_errors.is_empty());
    let session = store.get_session("thread-1").unwrap().unwrap();
    assert!(!session.codex_archive_pending);
    assert!(!codex.state.lock().archived.contains("thread-1"));

    codex.state.lock().archived.insert("thread-1".to_string());
    let archived = service.reconcile_archive("thread-1").await.unwrap();
    assert!(archived.is_archived());
    assert!(!archived.codex_archive_pending);
    assert_eq!(codex.state.lock().unarchive_calls.len(), 2);

    // A missing reply is already confirmed by the authoritative index.
    store.set_archive_pending("thread-1", true).unwrap();
    let confirmed = service.reconcile_archive("thread-1").await.unwrap();
    assert!(!confirmed.codex_archive_pending);
    assert_eq!(codex.state.lock().archive_calls.len(), 3);
}

#[tokio::test]
async fn delete_calls_codex_for_present_threads_and_cleans_missing_locally() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("project");
    fs::create_dir(&project_dir).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex.clone(), sink);
    let project = add_project(&service, &project_dir, "Project");
    seed_session(&store, project.id, "thread-1");
    store
        .enqueue_message("thread-1", "queued", &[], &[], 1)
        .unwrap();
    codex.add_thread("thread-1", Some("Thread"), "", 1_000);

    codex.state.lock().fail_delete = true;
    let error = service.thread_delete("thread-1").await.unwrap_err();
    assert_eq!(error.code, codes::CODEX_UNAVAILABLE);
    assert!(store.get_session("thread-1").unwrap().is_some());
    assert_eq!(store.list_queue("thread-1").unwrap().len(), 1);

    codex.state.lock().fail_delete = false;
    service.thread_delete("thread-1").await.unwrap();
    assert_eq!(
        codex.state.lock().delete_calls,
        vec!["thread-1", "thread-1"]
    );
    assert!(store.get_session("thread-1").unwrap().is_none());
    assert!(store.list_queue("thread-1").unwrap().is_empty());

    seed_session(&store, project.id, "thread-missing");
    let listed = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
            &HashMap::new(),
        )
        .await
        .unwrap();
    assert!(listed[0].session.missing);
    codex.state.lock().fail_delete = true;
    service.thread_delete("thread-missing").await.unwrap();
    assert!(store.get_session("thread-missing").unwrap().is_none());
    assert!(
        !codex
            .state
            .lock()
            .delete_calls
            .contains(&"thread-missing".to_string())
    );

    let error = service
        .thread_delete("not-a-relay-thread")
        .await
        .unwrap_err();
    assert_eq!(error.code, codes::SESSION_NOT_FOUND);
}

#[tokio::test]
async fn drafts_and_settings_roundtrip() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("project");
    fs::create_dir(&project_dir).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex, sink);
    let project = add_project(&service, &project_dir, "Project");
    let draft_attachments = vec![attachment("one.png"), attachment("two.png")];
    let saved = service
        .draft_save(
            &ConversationTarget::project(project.id),
            DraftInput {
                attachments: draft_attachments.clone(),
                ..message("hello")
            },
        )
        .unwrap();
    assert_eq!(saved.input.attachments, draft_attachments);
    assert_eq!(
        service
            .draft_get(&ConversationTarget::project(project.id))
            .unwrap()
            .unwrap(),
        saved
    );
    service
        .draft_clear(&ConversationTarget::project(project.id))
        .unwrap();
    assert!(
        service
            .draft_get(&ConversationTarget::project(project.id))
            .unwrap()
            .is_none()
    );

    let defaults = service.settings_get().unwrap();
    assert_eq!(defaults, AppSettings::default());
    let updated = service
        .settings_update(&SettingsUpdate {
            theme: Some(Theme::Dark),
            language: Some(Language::ZhCn),
            default_approval_preset: Some(ApprovalPreset::AutoReview),
            codex_path: Some("  /opt/codex  ".to_string()),
            last_project_id: Some(project.id),
            last_thread_id: Some("thread-1".to_string()),
            sidebar_visible: Some(false),
            ..SettingsUpdate::default()
        })
        .unwrap();
    assert_eq!(updated.theme, Theme::Dark);
    assert_eq!(updated.language, Language::ZhCn);
    assert_eq!(updated.default_approval_preset, ApprovalPreset::AutoReview);
    assert_eq!(updated.codex_path.as_deref(), Some("/opt/codex"));
    assert_eq!(updated.last_project_id, Some(project.id));
    assert_eq!(updated.last_thread_id.as_deref(), Some("thread-1"));
    assert!(!updated.sidebar_visible);

    let cleared = service
        .settings_update(&SettingsUpdate {
            clear_codex_path: true,
            clear_last_project: true,
            clear_last_thread: true,
            ..SettingsUpdate::default()
        })
        .unwrap();
    assert!(cleared.codex_path.is_none());
    assert!(cleared.last_project_id.is_none());
    assert!(cleared.last_thread_id.is_none());
    assert_eq!(cleared.theme, Theme::Dark);
}

#[tokio::test]
async fn project_validation_rename_models_and_search_work() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("project");
    fs::create_dir(&project_dir).unwrap();
    let file_path = temp.path().join("not-a-directory.txt");
    fs::write(&file_path, "file").unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    codex.seed_models();
    codex.seed_modes();
    codex.seed_file("main.rs");
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex.clone(), sink);

    let missing = service.projects_add("", None, None).unwrap_err();
    assert_eq!(missing.code, codes::PROJECT_PATH_INVALID);
    let not_found = service
        .projects_add(temp.path().join("nope").to_str().unwrap(), None, None)
        .unwrap_err();
    assert_eq!(not_found.code, codes::PROJECT_PATH_INVALID);
    let not_dir = service
        .projects_add(file_path.to_str().unwrap(), None, None)
        .unwrap_err();
    assert_eq!(not_dir.code, codes::PROJECT_PATH_INVALID);

    let project = add_project(&service, &project_dir, "Project");
    let renamed = service.projects_rename(project.id, "  Renamed  ").unwrap();
    assert_eq!(renamed.display_name, "Renamed");
    assert_eq!(
        service.projects_rename(project.id, "  ").unwrap_err().code,
        codes::INVALID_REQUEST
    );

    assert_eq!(service.models_list().await.unwrap().len(), 1);
    assert_eq!(service.collaboration_modes_list().await.unwrap().len(), 1);
    let files = service
        .files_search(&ConversationTarget::project(project.id), "  main ")
        .await
        .unwrap();
    assert_eq!(files[0].file_name, "main.rs");
    let primary = project.primary_folder().unwrap().path.clone();
    assert_eq!(
        codex.state.lock().file_search_calls,
        vec![(primary.clone(), vec![primary], "main".to_string())]
    );
    assert!(
        service
            .files_search(&ConversationTarget::project(project.id), "   ")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        service
            .files_search(&ConversationTarget::project(999_999), "main")
            .await
            .unwrap_err()
            .code,
        codes::PROJECT_NOT_FOUND
    );
}

#[tokio::test]
async fn startup_reconciliation_adopts_external_archive_changes_and_marks_missing_threads() {
    let temp = tempdir().unwrap();
    let project_dir = temp.path().join("project");
    fs::create_dir(&project_dir).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), codex.clone(), sink.clone());
    let project = add_project(&service, &project_dir, "Project");

    seed_session(&store, project.id, "relay-active");
    seed_session(&store, project.id, "relay-archived");
    store
        .set_session_archived("relay-archived", Some(1_000))
        .unwrap();
    store.set_archive_pending("relay-archived", false).unwrap();
    seed_session(&store, project.id, "relay-missing");

    codex.add_thread("relay-active", Some("Active"), "", 1_000);
    codex.add_thread("relay-archived", Some("Archived"), "", 2_000);
    codex
        .state
        .lock()
        .archived
        .insert("relay-active".to_string());

    let errors = service.reconcile_archives_on_startup().await;
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");

    let codex_state = codex.state.lock();
    assert!(codex_state.archived.contains("relay-active"));
    assert!(!codex_state.archived.contains("relay-archived"));
    assert!(codex_state.archive_calls.is_empty());
    assert!(codex_state.unarchive_calls.is_empty());
    drop(codex_state);

    for (id, archived) in [("relay-active", true), ("relay-archived", false)] {
        let local = store.visible_session(id).unwrap();
        assert_eq!(local.is_archived(), archived);
        assert!(!local.missing && !local.codex_archive_pending);
    }
    assert!(store.get_session("relay-missing").unwrap().unwrap().missing);
    assert!(sink.changed_project(project.id));
}

#[tokio::test]
async fn transient_read_and_recovered_history_never_allow_local_cleanup() {
    let temp = tempdir().unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let service = new_service(
        store.clone(),
        codex.clone(),
        Arc::new(RecordingSink::default()),
    );
    let project = add_project(&service, temp.path(), "Project");
    seed_session(&store, project.id, "fork");
    codex.state.lock().fail_read = true;
    let sessions = service
        .sessions_list(
            SessionScope::Project {
                project_id: project.id,
            },
            false,
            &HashMap::new(),
        )
        .await
        .unwrap();
    assert!(!sessions[0].session.missing);
    assert_eq!(service.reconcile_archives_on_startup().await.len(), 1);
    assert!(!store.get_session("fork").unwrap().unwrap().missing);
    codex.state.lock().fail_read = false;
    assert_eq!(
        service.reconcile_archive("fork").await.unwrap_err().code,
        codes::SESSION_MISSING
    );
    codex.add_thread("fork", None, "visible again", 2000);
    assert!(service.cleanup_missing("fork").await.is_err());
    assert!(!store.get_session("fork").unwrap().unwrap().missing);
    assert!(codex.state.lock().delete_calls.is_empty());
}

#[tokio::test]
async fn folder_membership_revision_and_visibility_follow_the_project_not_the_path() {
    use relay_lib::core::model::DirectorySource;
    let root = tempdir().unwrap();
    let extra = root.path().join("extra");
    fs::create_dir(&extra).unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let codex = Arc::new(FakeCodex::default());
    let service = new_service(
        store.clone(),
        codex.clone(),
        Arc::new(RecordingSink::default()),
    );
    let a = add_project(&service, root.path(), "A");
    let b = add_project(&service, root.path(), "B");
    assert_ne!(a.id, b.id);
    assert_ne!(a.primary_folder_id, b.primary_folder_id);
    assert_eq!(
        a.primary_folder().unwrap().path,
        b.primary_folder().unwrap().path
    );
    assert!(
        store
            .set_primary_folder(a.id, &b.primary_folder_id)
            .is_err()
    );
    let extended = store
        .add_project_folder(a.id, extra.to_str().unwrap())
        .unwrap();
    assert_eq!(extended.folders.len(), 2);
    assert_eq!(extended.folder_revision, a.folder_revision + 1);
    assert!(
        store
            .add_project_folder(a.id, extra.join(".").to_str().unwrap())
            .is_err()
    );
    assert_eq!(store.get_project(a.id).unwrap(), extended);
    let session = seed_session(&store, a.id, "project-root");
    let target = ConversationTarget::session(&session.thread_id);
    let switched = store
        .set_primary_folder(a.id, &extended.folders[1].id)
        .unwrap();
    let location = store.resolve_target(&target).unwrap().unwrap();
    assert_eq!(location.folder_revision, Some(a.folder_revision + 2));
    assert_eq!(location.roots.len(), 2);
    assert_eq!(location.cwd, extended.folders[1].path);
    assert_eq!(
        location,
        store
            .resolve_target(&ConversationTarget::project(a.id))
            .unwrap()
            .unwrap()
    );
    service.files_search(&target, "notes").await.unwrap();

    let dir = store
        .register_directory(root.path().to_str().unwrap(), DirectorySource::User)
        .unwrap();
    let independent = store.directory_location(dir.id).unwrap();
    store
        .insert_session(&Session::new(
            "solo".into(),
            &independent,
            ThreadOptions::default(),
            2,
        ))
        .unwrap();
    codex.add_thread("solo", Some("Notes"), "Notes", 3);
    let solo = ConversationTarget::session("solo");
    assert_eq!(
        store.resolve_target(&solo).unwrap(),
        Some(independent.clone())
    );
    service.files_search(&solo, "solo").await.unwrap();
    assert!(
        service
            .files_search(&ConversationTarget::NewIndependent, "blank")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        codex.state.lock().file_search_calls,
        vec![
            (
                location.cwd.clone(),
                location.available_roots.clone(),
                "notes".into()
            ),
            (dir.path.clone(), vec![dir.path.clone()], "solo".into())
        ]
    );
    assert_eq!(store.list_sessions(None, true).unwrap().len(), 2);
    service.projects_remove(a.id).unwrap();
    assert!(store.visible_session("project-root").is_err());
    assert!(store.resolve_target(&target).is_err());
    assert!(service.draft_get(&target).is_err());
    assert!(service.thread_delete("project-root").await.is_err());
    assert!(codex.state.lock().delete_calls.is_empty());
    assert_eq!(store.list_sessions(None, true).unwrap().len(), 1);
    let summaries = service
        .sessions_list(SessionScope::Independent, false, &HashMap::new())
        .await
        .unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].session.thread_id, "solo");
    service.thread_archive("solo").await.unwrap();
    assert!(store.visible_session("solo").unwrap().is_archived());
    assert!(
        store
            .list_sessions(Some(SessionScope::Independent), false)
            .unwrap()
            .is_empty()
    );
    service.thread_unarchive("solo").await.unwrap();
    assert!(!store.visible_session("solo").unwrap().is_archived());
    let restored = add_project(&service, &extra, "Restored");
    assert_eq!(restored.id, switched.id);
    assert_eq!(restored.folders, switched.folders);
    assert_eq!(store.visible_session("project-root").unwrap(), session);
}

#[test]
fn shared_primary_requires_an_explicit_restore_and_rechecks_the_choice() {
    let root = tempdir().unwrap();
    let path = root.path().to_str().unwrap();
    let other = tempdir().unwrap();
    let store = Arc::new(Store::open_in_memory().unwrap());
    let sink = Arc::new(RecordingSink::default());
    let service = new_service(store.clone(), Arc::new(FakeCodex::default()), sink.clone());
    let a = add_project(&service, root.path(), "Same name");
    let b = add_project(&service, root.path(), "Same name");
    let unrelated = add_project(&service, other.path(), "Unrelated");
    let a_session = seed_session(&store, a.id, "thread-a");
    let b_session = seed_session(&store, b.id, "thread-b");
    let a_target = ConversationTarget::project(a.id);
    let b_target = ConversationTarget::project(b.id);
    let a_draft = service.draft_save(&a_target, message("draft A")).unwrap();
    let b_draft = service.draft_save(&b_target, message("draft B")).unwrap();
    for id in [a.id, b.id, unrelated.id] {
        service.projects_remove(id).unwrap();
    }
    sink.events.lock().clear();

    let ProjectAddResult::ChooseRestore { candidates } = service
        .projects_add(root.path().join(".").to_str().unwrap(), None, None)
        .unwrap()
    else {
        panic!("must choose among removed projects")
    };
    let ids: HashSet<_> = candidates.iter().map(|item| item.id).collect();
    assert_eq!(ids, HashSet::from([a.id, b.id]));
    assert!(
        service
            .projects_add(path, None, Some(unrelated.id))
            .is_err()
    );
    assert!(service.projects_list().unwrap().is_empty());
    assert!(store.list_sessions(None, true).unwrap().is_empty());
    assert!(sink.events.lock().is_empty());

    let result = service.projects_add(path, None, Some(a.id)).unwrap();
    assert_eq!(result, ProjectAddResult::Added { project: a.clone() });
    assert!(sink.changed_project(a.id));
    assert!(!sink.changed_project(b.id));
    assert_eq!(store.list_sessions(None, true).unwrap(), vec![a_session]);
    assert_eq!(service.draft_get(&a_target).unwrap(), Some(a_draft));
    assert!(service.draft_get(&b_target).is_err());

    // A stale selection must not fall through to the now unique candidate B.
    assert!(service.projects_add(path, None, Some(a.id)).is_err());
    assert_eq!(service.projects_list().unwrap(), vec![a]);
    let restored = service.projects_add(path, None, None).unwrap();
    assert_eq!(restored, ProjectAddResult::Added { project: b });
    assert_eq!(store.visible_session("thread-b").unwrap(), b_session);
    assert_eq!(service.draft_get(&b_target).unwrap(), Some(b_draft));
}

#[test]
fn drafts_are_isolated_across_targets_and_snapshots_survive_restart() {
    use relay_lib::core::model::{ItemPosition, ReadingState, ReferenceSnapshot, TextSelection};
    let root = tempdir().unwrap();
    let path = root.path().join(relay_lib::store::DATABASE_FILENAME);
    let store = Store::open(&path).unwrap();
    let ProjectAddResult::Added { project: a } = store
        .add_project(root.path().to_str().unwrap(), Some("A"), None, 1)
        .unwrap()
    else {
        panic!("expected a unique project")
    };
    let ProjectAddResult::Added { project: b } = store
        .add_project(root.path().to_str().unwrap(), Some("B"), None, 2)
        .unwrap()
    else {
        panic!("expected a unique project")
    };
    seed_session(&store, a.id, "one");
    let position = ItemPosition {
        turn_id: "turn".into(),
        item_id: "item".into(),
    };
    let mut fork = Session::new(
        "two".into(),
        &store
            .resolve_target(&ConversationTarget::project(a.id))
            .unwrap()
            .unwrap(),
        ThreadOptions::default(),
        3,
    );
    fork.forked_from = Some("one".into());
    fork.fork_position = Some(position.clone());
    fork.pin_order = Some(2);
    fork.last_sent_at = Some(10);
    fork.reading_state = Some(ReadingState {
        anchor: Some(position.clone()),
        offset: -10,
        at_bottom: false,
        last_read: None,
        manual_unread: true,
        auto_unread: true,
        first_unread: Some(position.clone()),
        anchor_index: Some(1),
    });
    let reading = fork.reading_state.take().unwrap();
    store.insert_session(&fork).unwrap();
    store.save_reading_state("two", &reading).unwrap();
    assert!(store.save_reading_state("unmanaged", &reading).is_err());
    fork.reading_state = Some(reading);
    let selection = TextSelection {
        anchor: 1,
        focus: 2,
    };
    let reference = ReferenceSnapshot {
        attachment_spans: Vec::new(),
        include_reference_blocks: false,
        title: "Source".into(),
        title_is_explicit: true,
        project_name: None,
        compact_start: Some(1),
        thread_id: "one".into(),
        position,
        selection: Some(selection.clone()),
        author: relay_lib::core::model::ReferenceAuthor::User,
        text: "excerpt".into(),
    };
    let targets = [
        ConversationTarget::NewIndependent,
        ConversationTarget::project(a.id),
        ConversationTarget::project(b.id),
        ConversationTarget::session("one"),
        ConversationTarget::session("two"),
    ];
    let mut saved = Vec::new();
    for (i, target) in targets.iter().enumerate() {
        let input = DraftInput {
            selection: Some(selection.clone()),
            references: vec![reference.clone()],
            attachments: vec![attachment("note.png")],
            ..message(&format!("draft {i}"))
        };
        saved.push(store.save_draft(target, input, 42).unwrap());
    }
    let queued = store
        .enqueue_message("two", "queued", &[attachment("file.png")], &[reference], 42)
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let keys = store.draft_targets().unwrap();
    assert_eq!(keys.len(), saved.len());
    for draft in &saved {
        assert!(keys.contains(&draft.target));
        assert_eq!(
            store.get_draft(&draft.target).unwrap().as_ref(),
            Some(draft)
        );
    }
    fork.last_sent_at = Some(42);
    assert_eq!(store.visible_session("two").unwrap(), fork);
    store.clear_draft(&targets[1]).unwrap();
    store.delete_session("one").unwrap();
    assert!(store.get_draft(&targets[1]).unwrap().is_none());
    assert!(store.get_draft(&targets[3]).unwrap().is_none());
    for i in [0, 2, 4] {
        assert_eq!(
            store.get_draft(&targets[i]).unwrap().as_ref(),
            Some(&saved[i])
        );
    }
    assert_eq!(store.list_queue("two").unwrap(), vec![queued]);
    assert_eq!(store.visible_session("two").unwrap(), fork);
}

#[test]
fn independent_root_and_draft_selection_persist_without_creating_a_project() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("catalog.db");
    let root = dir.path().join("custom");
    fs::create_dir(&root).unwrap();
    let store = Store::open(&db).unwrap();
    store
        .update_settings(&SettingsUpdate {
            independent_root: Some(root.to_str().unwrap().into()),
            clear_last_project: true,
            clear_last_thread: true,
            ..Default::default()
        })
        .unwrap();
    drop(store);
    let store = Store::open(&db).unwrap();
    let settings = store.get_settings().unwrap();
    assert!(settings.last_independent_draft);
    assert_eq!(
        settings.independent_root.unwrap(),
        relay_lib::core::directories::normalize_directory(root.to_str().unwrap()).unwrap()
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    assert!(store.list_projects().unwrap().is_empty());
    let reset = store
        .update_settings(&SettingsUpdate {
            clear_independent_root: true,
            last_project_id: Some(3),
            ..Default::default()
        })
        .unwrap();
    assert!(!reset.last_independent_draft);
    assert!(reset.independent_root.is_none());
}

#[tokio::test]
async fn sidebar_order_survives_restart_and_archive_clears_pins_even_when_sync_fails() {
    use relay_lib::core::model::{DirectorySource, SidebarChange, SidebarLayout};
    let root = tempdir().unwrap();
    let path = root.path().join("sidebar.db");
    let store = Arc::new(Store::open(&path).unwrap());
    let codex = Arc::new(FakeCodex::default());
    let service = new_service(
        store.clone(),
        codex.clone(),
        Arc::new(RecordingSink::default()),
    );
    let a = add_project(&service, root.path(), "A");
    let b = add_project(&service, root.path(), "B");
    assert_eq!(service.projects_list().unwrap()[0].id, b.id);
    service
        .change_sidebar(&SidebarChange::MoveProject {
            project_id: a.id,
            target_id: b.id,
        })
        .unwrap();
    let layout = SidebarLayout {
        width: 336,
        pinned_collapsed: true,
        collapsed_projects: vec![a.id],
        expanded_projects: vec![b.id],
        ..Default::default()
    };
    service
        .settings_update(&SettingsUpdate {
            sidebar_layout: Some(layout.clone()),
            sidebar_visible: Some(false),
            ..Default::default()
        })
        .unwrap();
    let project = seed_session(&store, a.id, "project");
    let dir = store
        .register_directory(root.path().to_str().unwrap(), DirectorySource::User)
        .unwrap();
    store
        .insert_session(&Session::new(
            "solo".into(),
            &store.directory_location(dir.id).unwrap(),
            ThreadOptions::default(),
            2,
        ))
        .unwrap();
    let pin = |id: &str| SidebarChange::Pin {
        thread_id: id.into(),
        pinned: true,
    };
    service.change_sidebar(&pin("project")).unwrap();
    service.change_sidebar(&pin("solo")).unwrap();
    let rank = |id| store.visible_session(id).unwrap().pin_order.unwrap();
    assert!(rank("solo") > rank("project"));
    let reorder = SidebarChange::MovePin {
        thread_id: "project".into(),
        target_id: "solo".into(),
    };
    service.change_sidebar(&reorder).unwrap();
    assert!(rank("solo") < rank("project"));
    store.touch_session_opened("solo", 999).unwrap();
    let draft = service
        .draft_save(&ConversationTarget::session("project"), message("unsent"))
        .unwrap();
    store
        .enqueue_message("project", "queued", &[], &[], 4)
        .unwrap();
    drop(service);
    drop(store);

    let store = Arc::new(Store::open(&path).unwrap());
    let service = new_service(
        store.clone(),
        codex.clone(),
        Arc::new(RecordingSink::default()),
    );
    assert_eq!(service.settings_get().unwrap().sidebar_layout, layout);
    assert!(!service.settings_get().unwrap().sidebar_visible);
    assert_eq!(service.projects_list().unwrap()[0].id, a.id);
    let solo = store.visible_session("solo").unwrap();
    let active = store.visible_session("project").unwrap();
    assert!(active.pin_order > solo.pin_order);
    assert_eq!(active.last_sent_at, Some(4));
    assert_eq!(solo.last_sent_at, None);
    assert_eq!(
        store.list_sessions(None, false).unwrap()[0].thread_id,
        "project"
    );

    codex.add_thread("project", Some("A"), "", 9000);
    codex.state.lock().fail_archive = true;
    let archived = service.thread_archive("project").await.unwrap();
    assert!(archived.codex_archive_pending && archived.is_archived());
    assert!(archived.pin_order.is_none());
    assert!(service.change_sidebar(&pin("project")).is_err());
    assert!(service.change_sidebar(&reorder).is_err());
    assert_eq!(store.visible_session("solo").unwrap(), solo);
    let restored = service.thread_unarchive("project").await.unwrap();
    assert_eq!(restored.project_id, project.project_id);
    assert_eq!(restored.last_sent_at, active.last_sent_at);
    assert!(restored.pin_order.is_none());
    assert_eq!(store.list_queue("project").unwrap().len(), 1);
    assert_eq!(
        service.draft_get(&draft.target).unwrap().as_ref(),
        Some(&draft)
    );
    service.projects_remove(a.id).unwrap();
    assert!(service.change_sidebar(&pin("project")).is_err());
    assert!(
        service
            .change_sidebar(&SidebarChange::MoveProject {
                project_id: b.id,
                target_id: a.id
            })
            .is_err()
    );
}
