use rusqlite::Connection;

use crate::core::errors::CoreResult;

pub(crate) struct Migration {
    pub version: i64,
    pub sql: &'static str,
}

pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: r#"
        CREATE TABLE projects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL UNIQUE,
            display_name TEXT NOT NULL,
            added_at INTEGER NOT NULL,
            removed_at INTEGER
        );

        CREATE TABLE sessions (
            thread_id TEXT PRIMARY KEY,
            project_id INTEGER NOT NULL REFERENCES projects(id),
            forked_from TEXT,
            created_at INTEGER NOT NULL,
            archived_at INTEGER,
            codex_archive_pending INTEGER NOT NULL DEFAULT 0,
            missing INTEGER NOT NULL DEFAULT 0,
            model_override TEXT,
            thinking_override TEXT,
            approval_preset TEXT NOT NULL DEFAULT 'readOnly',
            plan_mode INTEGER NOT NULL DEFAULT 0,
            last_opened_at INTEGER
        );

        CREATE INDEX idx_sessions_project ON sessions(project_id);
        CREATE INDEX idx_sessions_archived ON sessions(archived_at);

        CREATE TABLE drafts (
            project_id INTEGER PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
            text TEXT NOT NULL,
            attachments_json TEXT NOT NULL DEFAULT '[]',
            updated_at INTEGER NOT NULL
        );

        CREATE TABLE queue_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            thread_id TEXT NOT NULL REFERENCES sessions(thread_id) ON DELETE CASCADE,
            text TEXT NOT NULL,
            attachments_json TEXT NOT NULL DEFAULT '[]',
            created_at INTEGER NOT NULL,
            order_index INTEGER NOT NULL
        );

        CREATE INDEX idx_queue_thread_order ON queue_items(thread_id, order_index, id);

        CREATE TABLE settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
    "#,
    },
    Migration {
        version: 2,
        sql: r#"
        ALTER TABLE queue_items ADD COLUMN claim_id TEXT;
        ALTER TABLE queue_items ADD COLUMN accepted INTEGER NOT NULL DEFAULT 0;
    "#,
    },
    Migration {
        version: 3,
        sql: "ALTER TABLE drafts ADD COLUMN options_json TEXT;",
    },
];

pub(crate) fn configure(conn: &Connection, in_memory: bool) -> CoreResult<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
    if !in_memory {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    }
    Ok(())
}

pub(crate) fn apply(conn: &mut Connection) -> CoreResult<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    for migration in MIGRATIONS {
        if migration.version <= current {
            continue;
        }

        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {};", migration.version))?;
        tx.commit()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{ApprovalPreset, DraftInput, DraftOptions};
    use crate::store::Store;

    #[test]
    fn draft_upgrade_preserves_content_and_cleanup_checks_option_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relay.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATIONS[0].sql).unwrap();
        conn.execute_batch(MIGRATIONS[1].sql).unwrap();
        conn.execute_batch(
            r#"PRAGMA user_version = 2;
               INSERT INTO projects VALUES (1, '/project', 'Project', 0, NULL);
               INSERT INTO drafts VALUES (1, 'draft', '[{"id":"1","path":"/image.png","name":null,"mimeType":null}]', 10);"#
        ).unwrap();
        drop(conn);
        let store = Store::open(&path).unwrap();
        let old = store.get_draft(1).unwrap().unwrap();
        assert_eq!(old.text, "draft");
        assert_eq!(old.attachments[0].path, "/image.png");
        assert!(old.options.is_none());
        let options = DraftOptions {
            model: Some("gpt-5".into()),
            thinking: Some("high".into()),
            approval_preset: Some(ApprovalPreset::WorkspaceWrite),
            plan_mode: true,
        };
        let mut input = DraftInput {
            text: old.text,
            attachments: old.attachments,
            options,
        };
        let sent = store.save_draft(1, input.clone(), 11).unwrap();
        input.options.plan_mode = false;
        let newer = store.save_draft(1, input, 11).unwrap();
        drop(store);
        let reopened = Store::open(&path).unwrap();
        reopened.clear_submitted_draft(&sent).unwrap();
        assert_eq!(reopened.get_draft(1).unwrap(), Some(newer.clone()));
        reopened.clear_submitted_draft(&newer).unwrap();
        assert!(reopened.get_draft(1).unwrap().is_none());
    }

    #[test]
    fn upgrade_preserves_queued_messages_in_order_and_claims_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relay.sqlite");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(MIGRATIONS[0].sql).unwrap();
        conn.execute_batch(
            "PRAGMA user_version = 1;
             INSERT INTO projects VALUES (1, '/project', 'Project', 0, NULL);
             INSERT INTO sessions(thread_id, project_id, created_at) VALUES ('thread', 1, 0);
             INSERT INTO queue_items(thread_id, text, created_at, order_index)
             VALUES ('thread', 'second', 1, 2), ('thread', 'first', 1, 1);",
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        let queue = store.list_queue("thread").unwrap();
        assert_eq!(queue.len(), 2);
        assert!(queue.iter().all(|item| !item.delivery_uncertain));
        let batch = store.claim_queue("thread", &[]).unwrap().unwrap();
        assert_eq!(
            batch.text,
            "first

second"
        );
        store.release_queue(batch).unwrap();
        let claimed = store.claim_queue("thread", &[]).unwrap().unwrap();
        drop(store);

        let reopened = Store::open(&path).unwrap();
        assert!(reopened.claim_queue("thread", &[]).unwrap().is_none());
        let queue = reopened.list_queue("thread").unwrap();
        assert_eq!(queue.len(), 2);
        assert!(queue.iter().all(|item| item.delivery_uncertain));
        reopened.acknowledge_queue(claimed).unwrap();
        assert!(reopened.list_queue("thread").unwrap().is_empty());
    }
}
