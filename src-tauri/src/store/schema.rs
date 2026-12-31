use rusqlite::{Connection, TransactionBehavior};

use crate::core::errors::{CoreError, CoreResult};

const VERSION: i64 = 5;
// Only links and attempt times survive exit. Queue IDs are monotonic after the
// queue is discarded. They cannot accidentally identify a subsequent item.
const DELIVERY: &str = "
    ALTER TABLE queue_items ADD COLUMN context_json TEXT;
    ALTER TABLE queue_items ADD COLUMN pause_json TEXT;
    CREATE TABLE delivery_receipts (
        client_id TEXT PRIMARY KEY,
        thread_id TEXT NOT NULL REFERENCES sessions(thread_id) ON DELETE CASCADE,
        attempted_at INTEGER NOT NULL,
        revision INTEGER UNIQUE,
        queue_id INTEGER UNIQUE,
        CHECK (revision IS NULL OR queue_id IS NULL)
    );
    CREATE INDEX idx_delivery_thread ON delivery_receipts(thread_id);
";
// Only the destination owns the snapshot, never the source or search index.
const REFERENCE_LINKS: &str = "
    CREATE TABLE reference_links (
        thread_id TEXT NOT NULL REFERENCES sessions(thread_id) ON DELETE CASCADE,
        client_id TEXT NOT NULL,
        snapshots TEXT NOT NULL,
        PRIMARY KEY(thread_id, client_id)
    );
";
pub(super) const FRAGMENTS: &str = include_str!("search_fragments.sql");
const SEARCH: &str = concat!(
    include_str!("search.sql"),
    include_str!("search_fragments.sql")
);
const APPLICATION_ID: i64 = 0x524C4159; // RLAY
const INITIAL_SCHEMA: &str = include_str!("schema.sql");
// A newer edit can replace a draft before its delivery is acknowledged.
// Keep the original revision outside the send queue, including across restart.
const HELD_DRAFTS: &str = "
    CREATE TABLE held_drafts (
        revision INTEGER PRIMARY KEY,
        project_id INTEGER REFERENCES projects(id) ON DELETE CASCADE,
        thread_id TEXT REFERENCES sessions(thread_id) ON DELETE CASCADE,
        input_json TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        CHECK (project_id IS NULL OR thread_id IS NULL)
    );
    CREATE INDEX idx_held_target ON held_drafts(project_id, thread_id);
";

pub(super) fn initialize(conn: &mut Connection, in_memory: bool) -> CoreResult<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
    initialize_schema(conn, INITIAL_SCHEMA)?;
    if !in_memory {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;")?;
    }
    Ok(())
}

fn initialize_schema(conn: &mut Connection, schema: &str) -> CoreResult<()> {
    // Serialize the empty check with creation, including across app instances.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i64 = tx.pragma_query_one(None, "user_version")?;
    let app_id: i64 = tx.pragma_query_one(None, "application_id")?;
    match (app_id, version) {
        (0, 0) if !tx.prepare("SELECT 1 FROM sqlite_schema")?.exists([])? => {
            tx.execute_batch(schema)?;
            tx.execute_batch(HELD_DRAFTS)?;
            tx.execute_batch(SEARCH)?;
            tx.execute_batch(REFERENCE_LINKS)?;
            tx.execute_batch(DELIVERY)?;
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
            tx.pragma_update(None, "user_version", VERSION)?;
        }
        (APPLICATION_ID, 1..=VERSION) => {
            // SQLite's integrity checks do not detect a missing column, index
            // or constraint. Let SQLite parse the DDL, without touching user data.
            let reference = Connection::open_in_memory()?;
            reference.execute_batch(INITIAL_SCHEMA)?;
            if version >= 2 {
                reference.execute_batch(HELD_DRAFTS)?;
            }
            if version >= 3 {
                reference.execute_batch(SEARCH)?;
            }
            if version >= 4 {
                reference.execute_batch(REFERENCE_LINKS)?;
            }
            if version >= 5 {
                reference.execute_batch(DELIVERY)?;
            }
            if definitions(&tx)? != definitions(&reference)? {
                return Err(CoreError::internal("Unexpected Relay database structure"));
            }
            if tx.pragma_query_one::<String>(None, "quick_check")? != "ok"
                || tx.prepare("PRAGMA foreign_key_check")?.exists([])?
            {
                return Err(CoreError::internal("Relay database integrity check failed"));
            }
            if version == 1 {
                tx.execute_batch(HELD_DRAFTS)?;
            }
            if version < 3 {
                tx.execute_batch(SEARCH)?;
            }
            if version < 4 {
                tx.execute_batch(REFERENCE_LINKS)?;
            }
            if version < 5 {
                tx.execute_batch(DELIVERY)?;
                tx.pragma_update(None, "user_version", VERSION)?;
            }
        }
        _ => {
            return Err(CoreError::internal(
                "Unrecognized Relay database or schema version",
            ));
        }
    }
    // Re-read older rendered bodies once. Cached raw fences can carry
    // incorrect Find offsets and link destinations that are no longer visible.
    // Leave unrelated search entries, titles and the user's pause setting alone.
    if tx.execute(
        "INSERT INTO settings(key, value) VALUES ('search_fragment_format', '3')
         ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
        [],
    )? != 0
        && version >= 3
    {
        tx.execute(
            "UPDATE search_threads SET state='pending', ticket=randomblob(16)
             WHERE state='ready' AND thread_id IN (
                 SELECT thread_id FROM reference_links
                 UNION SELECT thread_id FROM search_fragments
                       WHERE instr(display, ?1)>0 OR instr(display, 'Untrusted reference · ')>0
                          OR instr(display, char(9))>0
             )",
            [crate::core::references::REFERENCE_LANGUAGE],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn definitions(conn: &Connection) -> CoreResult<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT GLOB 'sqlite_*'
         ORDER BY type, name",
    )?;
    let rows = stmt.query_map([], |row| Ok(row.get::<_, String>(0)?.replace("\r\n", "\n")))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{
        ConversationTarget, DirectorySource, DraftInput, DraftOptions, ProjectAddResult, Session,
        ThreadOptions,
    };
    use crate::store::{DATABASE_FILENAME, Store};
    use rusqlite::params;
    use std::fs;

    #[test]
    fn v3_upgrades_without_replacing_drafts_or_the_search_index() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(INITIAL_SCHEMA).unwrap();
        conn.execute_batch(HELD_DRAFTS).unwrap();
        conn.execute_batch(SEARCH).unwrap();
        conn.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        conn.pragma_update(None, "user_version", 3).unwrap();
        conn.execute(
            "INSERT INTO drafts(input_json,updated_at) VALUES ('{}',1)",
            [],
        )
        .unwrap();
        initialize(&mut conn, true).unwrap();
        initialize(&mut conn, true).unwrap();
        assert!(
            conn.prepare("SELECT * FROM reference_links")
                .unwrap()
                .query([])
                .unwrap()
                .next()
                .unwrap()
                .is_none()
        );
        assert!(
            conn.prepare("SELECT * FROM drafts")
                .unwrap()
                .exists([])
                .unwrap()
        );
        assert!(conn.prepare("SELECT * FROM search_threads").is_ok());
    }

    #[test]
    fn v2_sessions_are_queued_without_importing_missing_threads() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(INITIAL_SCHEMA).unwrap();
        conn.execute_batch(HELD_DRAFTS).unwrap();
        conn.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn.execute_batch(
            "INSERT INTO directories(id,path,source) VALUES (1,'sample','user');
             INSERT INTO sessions(thread_id,directory_id,created_at,missing)
                VALUES ('a',1,1,0),('b',1,2,1);",
        )
        .unwrap();
        initialize(&mut conn, true).unwrap();
        initialize(&mut conn, true).unwrap();
        assert_eq!(
            conn.query_row(
                "SELECT group_concat(thread_id) FROM search_threads WHERE state='pending'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "a"
        );
    }

    #[test]
    fn opening_v1_keeps_the_editor_and_adds_recovery_without_queueing() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(DATABASE_FILENAME);
        let old = Connection::open(&path).unwrap();
        old.execute_batch(INITIAL_SCHEMA).unwrap();
        old.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();
        let original = DraftInput {
            text: "first".into(),
            ..Default::default()
        };
        old.execute(
            "INSERT INTO drafts(input_json, updated_at) VALUES (?1, 1)",
            [serde_json::to_string(&original).unwrap()],
        )
        .unwrap();
        drop(old);

        let target = ConversationTarget::NewIndependent;
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), VERSION);
        let first = store.get_draft(&target).unwrap().unwrap();
        assert_eq!(first.input, original);
        store.hold_draft(&target, first.revision).unwrap();
        store.hold_draft(&target, first.revision).unwrap();
        let second = store
            .save_draft(
                &target,
                DraftInput {
                    text: "second".into(),
                    ..Default::default()
                },
                2,
            )
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.held_drafts(&target).unwrap(), vec![first.clone()]);
        assert_eq!(store.get_draft(&target).unwrap(), Some(second));
        assert_eq!(store.draft_targets().unwrap(), vec![target.clone()]);
        store.clear_draft(&target).unwrap();
        assert_eq!(store.draft_targets().unwrap(), vec![target.clone()]);
        store
            .discard_held_draft(&ConversationTarget::project(5), first.revision)
            .unwrap();
        assert_eq!(store.held_drafts(&target).unwrap(), vec![first.clone()]);
        store.discard_held_draft(&target, first.revision).unwrap();
        assert!(store.draft_targets().unwrap().is_empty());
    }

    #[test]
    fn interruption_rolls_back_schema_and_retry_leaves_other_files_alone() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(DATABASE_FILENAME);
        let legacy = root.path().join("relay.db");
        let history = root.path().join("history.jsonl");
        let file = root.path().join("work.txt");
        fs::write(&history, "original").unwrap();
        fs::write(&file, "user file").unwrap();
        let old = Connection::open(&legacy).unwrap();
        old.execute_batch("CREATE TABLE projects(path TEXT); INSERT INTO projects VALUES ('legacy'); PRAGMA user_version = 3;").unwrap();
        drop(old);
        let original_db = fs::read(&legacy).unwrap();

        let mut conn = Connection::open(&path).unwrap();
        let interrupted = format!("{INITIAL_SCHEMA} INSERT INTO missing_table VALUES (1);");
        assert!(initialize_schema(&mut conn, &interrupted).is_err());
        assert_eq!(
            conn.pragma_query_one::<i64>(None, "user_version").unwrap(),
            0
        );
        assert_eq!(
            conn.pragma_query_one::<i64>(None, "application_id")
                .unwrap(),
            0
        );
        assert!(
            !conn
                .prepare("SELECT 1 FROM sqlite_schema")
                .unwrap()
                .exists([])
                .unwrap()
        );
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), VERSION);
        assert!(store.list_projects().unwrap().is_empty());
        let ProjectAddResult::Added { project } = store
            .add_project(root.path().to_str().unwrap(), Some("Demo"), None, 1)
            .unwrap()
        else {
            panic!("expected a unique project")
        };
        let target = ConversationTarget::project(project.id);
        let location = store.resolve_target(&target).unwrap().unwrap();
        let session = Session::new("fresh".into(), &location, ThreadOptions::default(), 2);
        store.insert_session(&session).unwrap();
        let schema_id: i64 = store
            .conn
            .lock()
            .pragma_query_one(None, "schema_version")
            .unwrap();
        drop(store);

        let reopened = Store::open(&path).unwrap();
        assert_eq!(
            reopened
                .conn
                .lock()
                .pragma_query_one::<i64>(None, "schema_version")
                .unwrap(),
            schema_id
        );
        assert_eq!(reopened.list_projects().unwrap(), vec![project]);
        assert_eq!(reopened.visible_session("fresh").unwrap(), session);
        assert_eq!(fs::read(&legacy).unwrap(), original_db);
        assert_eq!(fs::read_to_string(history).unwrap(), "original");
        assert_eq!(fs::read_to_string(file).unwrap(), "user file");
    }

    #[test]
    fn unknown_schema_version_or_corrupt_file_is_never_reset() {
        let root = tempfile::tempdir().unwrap();
        for (name, sql) in [
            ("foreign", "CREATE TABLE other (value TEXT)"),
            (
                "future",
                "PRAGMA application_id = 123; PRAGMA user_version = 999",
            ),
            ("corrupt", ""),
        ] {
            let path = root.path().join(name);
            if sql.is_empty() {
                fs::write(&path, "not a database").unwrap();
            } else {
                Connection::open(&path).unwrap().execute_batch(sql).unwrap();
            }
            let before = fs::read(&path).unwrap();
            assert!(Store::open(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn same_version_with_missing_or_replaced_objects_is_rejected_without_repair() {
        let root = tempfile::tempdir().unwrap();
        for (name, sql) in [
            ("index", "DROP INDEX idx_independent_draft"),
            ("column", "ALTER TABLE drafts DROP COLUMN input_json"),
            (
                "view",
                "DROP VIEW visible_sessions; CREATE VIEW visible_sessions AS SELECT * FROM sessions",
            ),
        ] {
            let path = root.path().join(name);
            let store = Store::open(&path).unwrap();
            store.conn.lock().execute_batch(sql).unwrap();
            drop(store);
            let before = fs::read(&path).unwrap();
            assert!(Store::open(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn sqlite_enforces_ownership_even_for_writes_outside_the_domain_layer() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_str().unwrap();
        let store = Store::open_in_memory().unwrap();
        let ProjectAddResult::Added { project: a } =
            store.add_project(path, Some("A"), None, 1).unwrap()
        else {
            panic!("expected a unique project")
        };
        let ProjectAddResult::Added { project: b } =
            store.add_project(path, Some("B"), None, 2).unwrap()
        else {
            panic!("expected a unique project")
        };
        let d = store
            .register_directory(path, DirectorySource::User)
            .unwrap();
        let location = store.directory_location(d.id).unwrap();
        let mut invalid = Session::new("invalid".into(), &location, ThreadOptions::default(), 1);
        invalid.project_id = Some(a.id);
        assert!(invalid.validate().is_err());
        invalid.project_id = None;
        invalid.directory_id = None;
        assert!(invalid.validate().is_err());

        let conn = store.conn.lock();
        for owners in [
            (None, None),
            (Some(a.id), Some(d.id)),
            (None, Some(d.id + 1)),
        ] {
            assert!(
                conn.execute(
                    "INSERT INTO sessions(thread_id, created_at, project_id, directory_id)
                                 VALUES ('bad', 0, ?1, ?2)",
                    owners
                )
                .is_err()
            );
        }
        assert!(
            conn.execute(
                "UPDATE projects SET primary_folder_id = ?1 WHERE id = ?2",
                params![b.primary_folder_id, a.id]
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "DELETE FROM project_folders WHERE id = ?1",
                [&a.primary_folder_id]
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO project_folders(id, project_id, path) VALUES ('duplicate', ?1, ?2)",
                params![a.id, a.primary_folder().unwrap().path]
            )
            .is_err()
        );
    }

    #[test]
    fn a_late_acknowledgement_cannot_clear_a_new_edit_or_recreated_draft() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(DATABASE_FILENAME);
        let store = Store::open(&path).unwrap();
        let target = ConversationTarget::NewIndependent;
        let mut input = DraftInput {
            text: "draft".into(),
            attachments: vec![crate::core::model::Attachment {
                path: "/image.png".into(),
                ..Default::default()
            }],
            options: DraftOptions {
                model: Some("gpt-5".into()),
                thinking: Some("high".into()),
                approval_preset: Some(crate::core::model::DraftApproval::Preset(
                    crate::core::model::ApprovalPreset::WorkspaceWrite,
                )),
                plan_mode: true,
            },
            ..Default::default()
        };
        let sent = store.save_draft(&target, input.clone(), 11).unwrap();
        input.options.plan_mode = false;
        let newer = store.save_draft(&target, input.clone(), 11).unwrap();
        drop(store);
        let reopened = Store::open(&path).unwrap();
        reopened.clear_submitted_draft(&sent).unwrap();
        assert_eq!(reopened.get_draft(&target).unwrap(), Some(newer.clone()));
        reopened.clear_submitted_draft(&newer).unwrap();
        assert!(reopened.get_draft(&target).unwrap().is_none());
        let recreated = reopened.save_draft(&target, input, 11).unwrap();
        assert!(recreated.revision > newer.revision);
        reopened.clear_submitted_draft(&newer).unwrap();
        assert_eq!(reopened.get_draft(&target).unwrap(), Some(recreated));
    }

    #[test]
    fn queue_exit_discards_payloads_but_preserves_attempted_delivery_ids() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(DATABASE_FILENAME);
        let store = Store::open(&path).unwrap();
        let dir = store
            .register_directory(root.path().to_str().unwrap(), DirectorySource::Relay)
            .unwrap();
        let session = Session::new(
            "thread".into(),
            &store.directory_location(dir.id).unwrap(),
            ThreadOptions::default(),
            0,
        );
        store.insert_session(&session).unwrap();
        let image = crate::core::model::Attachment {
            path: "/image.png".into(),
            ..Default::default()
        };
        store
            .enqueue_message("thread", "first", std::slice::from_ref(&image), &[], 1)
            .unwrap();
        store
            .enqueue_message("thread", "second", &[], &[], 1)
            .unwrap();
        let queue = store.list_queue("thread").unwrap();
        assert_eq!(queue.len(), 2);
        assert!(queue.iter().all(|item| !item.delivery_uncertain));
        let first = &queue[0];
        assert_eq!(first.attachments, vec![image]);
        let receipt = crate::core::model::DeliveryReceipt {
            thread_id: "thread".into(),
            client_id: uuid::Uuid::new_v4().to_string(),
            revision: None,
            queue_id: Some(first.id),
        };
        store.begin_delivery(&receipt, None, None, 10).unwrap();
        assert!(store.list_queue("thread").unwrap()[0].delivery_uncertain);
        drop(store);

        let reopened = Store::open(&path).unwrap();
        reopened.discard_queues().unwrap();
        assert!(reopened.list_queue("thread").unwrap().is_empty());
        assert_eq!(
            reopened
                .receipts(&ConversationTarget::session("thread"))
                .unwrap(),
            std::slice::from_ref(&receipt)
        );
        reopened
            .finish_delivery(&receipt, crate::store::DeliveryResolution::Delivered)
            .unwrap();
        assert_eq!(
            reopened.visible_session("thread").unwrap().last_sent_at,
            Some(1)
        );
    }
}
