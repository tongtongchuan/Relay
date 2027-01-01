mod context_usage;
mod directories;
mod drafts;
mod forks;
pub(crate) mod home;
mod independent;
mod queue;
mod receipts;
mod resolved;
mod schema;
mod search;
mod sidebar;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod staging;
mod trash;

pub(crate) use receipts::DeliveryResolution;

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{
    AppSettings, ApprovalPreset, Attachment, Draft, Language, ReadingState, ReferenceSnapshot,
    Session, SessionScope, SettingsUpdate, Theme, ThreadOptions,
};

pub const DATABASE_FILENAME: &str = "relay-independent.sqlite3";

/// Concrete SQLite store owned by Relay.
///
/// This file is the shared Store interface. The catalog implementation fills in these
/// operations; Relay's runtime and facade only use this interface.
pub struct Store {
    conn: Mutex<Connection>,
    active_home: Option<crate::core::directories::ActiveHome>,
}

const SESSION_COLUMNS: &str = "s.thread_id, s.project_id, s.forked_from, s.created_at, \
    s.archived_at, s.codex_archive_pending, s.missing, s.model_override, s.thinking_override, \
    s.approval_preset, s.plan_mode, s.last_opened_at, s.directory_id, s.fork_position_json, s.last_sent_at, s.pin_order, s.reading_state_json";

fn session_list_sql(scoped: bool) -> String {
    // An OR guard for unscoped reads prevents SQLite from seeking by project.
    // IS also matches NULL for the independent scope.
    let owner = if scoped {
        " AND s.project_id IS ?2"
    } else {
        ""
    };
    format!(
        "SELECT {SESSION_COLUMNS} FROM visible_sessions s
         WHERE (?1 OR s.archived_at IS NULL){owner}
         ORDER BY COALESCE(s.last_sent_at, s.created_at) DESC, s.thread_id ASC"
    )
}

#[test]
fn scoped_session_lists_seek_by_project_even_for_independent_threads() {
    let store = Store::open_in_memory().unwrap();
    let conn = store.conn.lock();
    let mut stmt = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {}", session_list_sql(true)))
        .unwrap();
    for id in [Some(1_i64), None] {
        let plan = stmt
            .query_map(params![true, id], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|step| step.contains("SEARCH s USING INDEX idx_sessions_project")),
            "{plan:?}"
        );
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn approval_preset_to_str(preset: ApprovalPreset) -> &'static str {
    match preset {
        ApprovalPreset::CodexDefault => "codexDefault",
        ApprovalPreset::ReadOnly => "readOnly",
        ApprovalPreset::WorkspaceWrite => "workspaceWrite",
        ApprovalPreset::AutoReview => "autoReview",
        ApprovalPreset::FullAccess => "fullAccess",
    }
}

fn approval_preset_from_str(value: &str) -> ApprovalPreset {
    match value {
        "codexDefault" => ApprovalPreset::CodexDefault,
        "workspaceWrite" => ApprovalPreset::WorkspaceWrite,
        "autoReview" => ApprovalPreset::AutoReview,
        "fullAccess" => ApprovalPreset::FullAccess,
        _ => ApprovalPreset::ReadOnly,
    }
}

#[test]
fn approval_storage_matches_ipc_and_round_trips() {
    use ApprovalPreset::*;
    for preset in [
        CodexDefault,
        ReadOnly,
        WorkspaceWrite,
        AutoReview,
        FullAccess,
    ] {
        let stored = approval_preset_to_str(preset);
        assert_eq!(serde_json::to_value(preset).unwrap(), stored);
        assert_eq!(approval_preset_from_str(stored), preset);
    }
    assert_eq!(approval_preset_from_str("unknown"), ReadOnly);
}

fn theme_to_str(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }
}

fn theme_from_str(value: &str) -> Theme {
    match value {
        "light" => Theme::Light,
        "dark" => Theme::Dark,
        _ => Theme::System,
    }
}

fn language_to_str(language: Language) -> &'static str {
    match language {
        Language::System => "system",
        Language::ZhCn => "zhCn",
        Language::En => "en",
    }
}

fn language_from_str(value: &str) -> Language {
    match value {
        "zhCn" => Language::ZhCn,
        "en" => Language::En,
        _ => Language::System,
    }
}

fn encode_attachments(attachments: &[Attachment]) -> CoreResult<String> {
    serde_json::to_string(attachments).map_err(|error| {
        CoreError::internal("Could not serialize attachment metadata")
            .with_detail(error.to_string())
    })
}

fn decode_attachments(json: &str) -> CoreResult<Vec<Attachment>> {
    if json.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(json).map_err(|error| {
        CoreError::internal("Stored attachment metadata is invalid").with_detail(error.to_string())
    })
}

fn json_column<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let value: String = row.get(index)?;
    serde_json::from_str(&value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn optional_json<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    index: usize,
) -> rusqlite::Result<Option<T>> {
    if row.get_ref(index)? == rusqlite::types::ValueRef::Null {
        Ok(None)
    } else {
        json_column(row, index).map(Some)
    }
}

fn session_from_row(row: &Row<'_>) -> rusqlite::Result<Session> {
    let approval_preset: String = row.get(9)?;
    Ok(Session {
        thread_id: row.get(0)?,
        project_id: row.get(1)?,
        forked_from: row.get(2)?,
        created_at: row.get(3)?,
        archived_at: row.get(4)?,
        codex_archive_pending: row.get::<_, i64>(5)? != 0,
        missing: row.get::<_, i64>(6)? != 0,
        options: ThreadOptions {
            model: row.get(7)?,
            thinking: row.get(8)?,
            approval_preset: approval_preset_from_str(&approval_preset),
            plan_mode: row.get::<_, i64>(10)? != 0,
        },
        last_opened_at: row.get(11)?,
        directory_id: row.get(12)?,
        fork_position: optional_json(row, 13)?,
        last_sent_at: row.get(14)?,
        pin_order: row.get(15)?,
        reading_state: optional_json(row, 16)?,
    })
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn delete_setting(conn: &Connection, key: &str) -> CoreResult<()> {
    conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(mut conn: Connection) -> CoreResult<Self> {
        schema::initialize(&mut conn, false)?;
        Ok(Self {
            conn: Mutex::new(conn),
            active_home: None,
        })
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let mut conn = Connection::open_in_memory()?;
        schema::initialize(&mut conn, true)?;
        Ok(Self {
            conn: Mutex::new(conn),
            active_home: None,
        })
    }

    pub fn schema_version(&self) -> CoreResult<i64> {
        let conn = self.conn.lock();
        Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    pub fn save_reading_state(&self, thread_id: &str, reading: &ReadingState) -> CoreResult<()> {
        let changed = self.conn.lock().execute(
            "UPDATE sessions SET reading_state_json=?2 WHERE thread_id=?1
             AND thread_id IN (SELECT thread_id FROM visible_sessions WHERE missing=0)",
            params![thread_id, serde_json::to_string(reading)?],
        )?;
        if changed == 0 {
            return Err(CoreError::not_found("Thread", thread_id));
        }
        Ok(())
    }

    pub fn insert_session(&self, session: &Session) -> CoreResult<()> {
        Self::insert_session_in(&self.conn.lock(), session)
    }

    fn insert_session_in(conn: &Connection, session: &Session) -> CoreResult<()> {
        session.validate()?;
        conn.execute(
            "INSERT INTO sessions (\
                thread_id, project_id, forked_from, created_at, archived_at, \
                codex_archive_pending, missing, model_override, thinking_override, \
                approval_preset, plan_mode, last_opened_at, directory_id, fork_position_json, last_sent_at, pin_order, reading_state_json\
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                session.thread_id,
                session.project_id,
                session.forked_from,
                session.created_at,
                session.archived_at,
                i64::from(session.codex_archive_pending),
                i64::from(session.missing),
                session.options.model,
                session.options.thinking,
                approval_preset_to_str(session.options.approval_preset),
                i64::from(session.options.plan_mode),
                session.last_opened_at,
                session.directory_id,
                session.fork_position.as_ref().map(serde_json::to_string).transpose()?,
                session.last_sent_at,
                session.pin_order,
                session.reading_state.as_ref().map(serde_json::to_string).transpose()?,
            ],
        )?;
        Ok(())
    }

    /// Includes removed registrations. Only use for identity checks, never authorization.
    pub fn get_session(&self, thread_id: &str) -> CoreResult<Option<Session>> {
        let conn = self.conn.lock();
        let sql = format!("SELECT {SESSION_COLUMNS} FROM sessions s WHERE s.thread_id = ?1");
        Ok(conn
            .query_row(&sql, params![thread_id], session_from_row)
            .optional()?)
    }

    pub(crate) fn record_references(
        &self,
        thread_id: &str,
        client_id: &str,
        references: &[ReferenceSnapshot],
    ) -> CoreResult<()> {
        self.conn.lock().execute(
            "INSERT INTO reference_links(thread_id,client_id,snapshots) VALUES (?1,?2,?3)",
            params![thread_id, client_id, serde_json::to_string(references)?],
        )?;
        Ok(())
    }

    pub(crate) fn remove_references(&self, thread_id: &str, client_id: &str) -> CoreResult<()> {
        self.conn.lock().execute(
            "DELETE FROM reference_links WHERE thread_id=?1 AND client_id=?2",
            params![thread_id, client_id],
        )?;
        Ok(())
    }

    pub(crate) fn reference_links(
        &self,
        thread_id: &str,
        client_id: &str,
    ) -> CoreResult<Vec<ReferenceSnapshot>> {
        Ok(self
            .conn
            .lock()
            .query_row(
                "SELECT snapshots FROM reference_links WHERE thread_id=?1 AND client_id=?2",
                params![thread_id, client_id],
                |row| json_column(row, 0),
            )
            .optional()?
            .unwrap_or_default())
    }

    /// Relay-managed roots, including archives, without a disk or Codex lookup.
    pub fn visible_session(&self, thread_id: &str) -> CoreResult<Session> {
        let sql =
            format!("SELECT {SESSION_COLUMNS} FROM visible_sessions s WHERE s.thread_id = ?1");
        self.conn
            .lock()
            .query_row(&sql, [thread_id], session_from_row)
            .optional()?
            .ok_or_else(|| CoreError::not_found("Thread", thread_id))
    }

    pub fn list_sessions(
        &self,
        scope: Option<SessionScope>,
        include_archived: bool,
    ) -> CoreResult<Vec<Session>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare_cached(&session_list_sql(scope.is_some()))?;
        let rows = match scope {
            Some(scope) => stmt.query_map(
                params![include_archived, scope.project_id()],
                session_from_row,
            )?,
            None => stmt.query_map([include_archived], session_from_row)?,
        };
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_session_archived(
        &self,
        thread_id: &str,
        archived_at: Option<i64>,
    ) -> CoreResult<()> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE sessions SET archived_at = ?1, pin_order = NULL, codex_archive_pending = 1
             WHERE thread_id = ?2",
            params![archived_at, thread_id],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::SESSION_NOT_FOUND,
                "Thread was not found",
            ));
        }
        Ok(())
    }

    // External notifications must not reverse a newer, unsynced local decision.
    pub(crate) fn apply_external_archive(
        &self,
        thread_id: &str,
        archived: bool,
    ) -> CoreResult<bool> {
        Ok(self.conn.lock().execute(
            "UPDATE sessions SET archived_at=?2, pin_order=NULL
             WHERE thread_id=?1 AND codex_archive_pending=0
               AND (archived_at IS NULL)=?3",
            params![thread_id, archived.then(now_ms), archived],
        )? == 1)
    }

    pub fn set_archive_pending(&self, thread_id: &str, pending: bool) -> CoreResult<()> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE sessions SET codex_archive_pending = ?1 WHERE thread_id = ?2",
            params![i64::from(pending), thread_id],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::SESSION_NOT_FOUND,
                "Thread was not found",
            ));
        }
        Ok(())
    }

    pub fn set_session_missing(&self, thread_id: &str, missing: bool) -> CoreResult<()> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE sessions SET missing = ?1 WHERE thread_id = ?2",
            params![i64::from(missing), thread_id],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::SESSION_NOT_FOUND,
                "Thread was not found",
            ));
        }
        Ok(())
    }

    pub fn update_session_options(
        &self,
        thread_id: &str,
        options: &ThreadOptions,
    ) -> CoreResult<Session> {
        self.apply_session_options(thread_id, options, None)
    }

    pub(crate) fn apply_session_options(
        &self,
        thread_id: &str,
        options: &ThreadOptions,
        draft: Option<&Draft>,
    ) -> CoreResult<Session> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "UPDATE sessions SET model_override = ?1, thinking_override = ?2, \
             approval_preset = ?3, plan_mode = ?4 WHERE thread_id = ?5 AND EXISTS (SELECT 1 FROM visible_sessions WHERE thread_id = ?5)",
            params![
                options.model,
                options.thinking,
                approval_preset_to_str(options.approval_preset),
                i64::from(options.plan_mode),
                thread_id,
            ],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::SESSION_NOT_FOUND,
                "Thread was not found",
            ));
        }
        if let Some(draft) = draft {
            Self::consume_approval(&tx, draft)?;
        }
        tx.commit()?;
        drop(conn);
        self.visible_session(thread_id)
    }

    pub fn touch_session_opened(&self, thread_id: &str, at: i64) -> CoreResult<()> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE sessions SET last_opened_at = ?1 WHERE thread_id = ?2",
            params![at, thread_id],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::SESSION_NOT_FOUND,
                "Thread was not found",
            ));
        }
        Ok(())
    }

    pub fn delete_session(&self, thread_id: &str) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM queue_items WHERE thread_id = ?1",
            params![thread_id],
        )?;
        // Only a definitively unsent first turn can release the deleted
        // thread. Accepted and ambiguous receipts must survive deletion.
        // Keep the effective session policy if deleting the empty thread
        // severs inheritance. A newer explicit selection wins.
        for table in ["drafts", "held_drafts"] {
            tx.execute(
                &format!("UPDATE {table} SET input_json=json_set(input_json, '$.options.approvalPreset', s.approval_preset)
                 FROM independent_starts i JOIN sessions s ON i.thread_id=s.thread_id
                 WHERE i.thread_id=?1 AND i.phase='created'
                   AND {table}.project_id IS NULL AND {table}.thread_id IS NULL
                   AND json_extract(input_json,'$.submissionId')=i.submission_id
                   AND json_extract(input_json,'$.options.approvalPreset') IS NULL"),
                [thread_id],
            )?;
        }
        tx.execute(
            "UPDATE independent_starts SET phase='allocated',thread_id=NULL
             WHERE thread_id=?1 AND phase='created'",
            [thread_id],
        )?;
        tx.execute(
            "DELETE FROM sessions WHERE thread_id = ?1",
            params![thread_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_settings(&self) -> CoreResult<AppSettings> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut values = HashMap::new();
        for row in rows {
            let (key, value) = row?;
            values.insert(key, value);
        }

        if self.active_home.is_some() {
            home::load_preferences(&conn, &mut values)?;
        }
        let codex_home = values.remove("codex_home");
        let mut settings = AppSettings {
            next_codex_home: self
                .active_home
                .as_ref()
                .map(|active| home::next_home(&active.info, codex_home.as_deref())),
            codex_home,
            active_codex_home: self.active_home.as_ref().map(|active| active.info.clone()),
            independent_root: values.remove("independent_root"),
            last_independent_draft: values.contains_key("last_independent_draft"),
            ..Default::default()
        };
        if let Some(value) = values.get("notifications") {
            settings.notifications = serde_json::from_str(value)?;
        }
        if let Some(value) = values.get("muted_project_ids") {
            settings.muted_project_ids = serde_json::from_str(value)?;
        }
        if let Some(value) = values.get("theme") {
            settings.theme = theme_from_str(value);
        }
        if let Some(value) = values.get("source_editor") {
            settings.source_editor = serde_json::from_str(value).unwrap_or_default();
        }
        if let Some(value) = values.get("language") {
            settings.language = language_from_str(value);
        }
        if let Some(value) = values.get("default_approval_preset") {
            settings.default_approval_preset = approval_preset_from_str(value);
        }
        if let Some(value) = values.get("codex_path") {
            settings.codex_path = Some(value.clone());
        }
        if let Some(value) = values.get("last_project_id") {
            settings.last_project_id = value.parse::<i64>().ok();
        }
        if let Some(value) = values.get("last_thread_id") {
            settings.last_thread_id = Some(value.clone());
        }
        if let Some(value) = values.get("sidebar_visible") {
            settings.sidebar_visible = value != "false";
        }
        if let Some(value) = values.get("sidebar_layout") {
            settings.sidebar_layout = serde_json::from_str(value)?;
        }
        Ok(settings)
    }

    pub fn update_settings(&self, update: &SettingsUpdate) -> CoreResult<AppSettings> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        let preference = |key: &str, value: Option<&str>| {
            if self.active_home.is_some() {
                home::write_preference(&tx, key, value)
            } else if let Some(value) = value {
                set_setting(&tx, key, value)
            } else {
                delete_setting(&tx, key)
            }
        };
        if let Some(notifications) = &update.notifications {
            preference(
                "notifications",
                Some(&serde_json::to_string(notifications)?),
            )?;
        }
        // Project IDs are local to the selected Codex home.
        if let Some(ids) = &update.muted_project_ids {
            set_setting(&tx, "muted_project_ids", &serde_json::to_string(ids)?)?;
        }
        if let Some(theme) = update.theme {
            preference("theme", Some(theme_to_str(theme)))?;
        }
        if let Some(editor) = update.source_editor {
            preference("source_editor", Some(&serde_json::to_string(&editor)?))?;
        }
        if let Some(language) = update.language {
            preference("language", Some(language_to_str(language)))?;
        }
        if update.clear_codex_home {
            preference("codex_home", None)?;
        } else if let Some(path) = &update.codex_home {
            let home = home::validate_override(path)?;
            preference("codex_home", home.as_deref())?;
        }
        if let Some(preset) = update.default_approval_preset {
            set_setting(
                &tx,
                "default_approval_preset",
                approval_preset_to_str(preset),
            )?;
        }

        if update.clear_codex_path {
            preference("codex_path", None)?;
        } else if let Some(path) = &update.codex_path {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                preference("codex_path", None)?;
            } else {
                preference("codex_path", Some(trimmed))?;
            }
        }

        if update.clear_independent_root {
            delete_setting(&tx, "independent_root")?;
        } else if let Some(path) = &update.independent_root {
            let root = crate::core::directories::normalize_directory(path)?;
            independent::check_isolation(&tx, Path::new(&root), independent::Destination::Root)?;
            set_setting(&tx, "independent_root", &root)?;
        }
        if update.clear_last_thread
            && (update.clear_last_project
                || (update.last_project_id.is_none()
                    && !tx
                        .prepare("SELECT 1 FROM settings WHERE key='last_project_id'")?
                        .exists([])?))
        {
            set_setting(&tx, "last_independent_draft", "1")?;
        } else if update.last_project_id.is_some() || update.last_thread_id.is_some() {
            delete_setting(&tx, "last_independent_draft")?;
        }

        if update.clear_last_project {
            delete_setting(&tx, "last_project_id")?;
        } else if let Some(project_id) = update.last_project_id {
            set_setting(&tx, "last_project_id", &project_id.to_string())?;
        }

        if update.clear_last_thread {
            delete_setting(&tx, "last_thread_id")?;
        } else if let Some(thread_id) = &update.last_thread_id {
            let trimmed = thread_id.trim();
            if trimmed.is_empty() {
                delete_setting(&tx, "last_thread_id")?;
            } else {
                set_setting(&tx, "last_thread_id", trimmed)?;
                // Switching to a cached replica bypasses thread_open.
                tx.execute(
                    "UPDATE sessions SET last_opened_at=?2 WHERE thread_id=?1
                    AND thread_id IN (SELECT thread_id FROM visible_sessions WHERE missing=0)",
                    params![trimmed, now_ms()],
                )?;
            }
        }

        if let Some(layout) = &update.sidebar_layout {
            set_setting(&tx, "sidebar_layout", &serde_json::to_string(layout)?)?;
        }
        if let Some(sidebar_visible) = update.sidebar_visible {
            set_setting(
                &tx,
                "sidebar_visible",
                if sidebar_visible { "true" } else { "false" },
            )?;
        }

        tx.commit()?;
        drop(conn);
        self.get_settings()
    }
}
