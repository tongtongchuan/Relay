mod migrations;
mod queue;

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{
    AppSettings, ApprovalPreset, Attachment, Draft, DraftInput, Language, Project, Session,
    SettingsUpdate, Theme, ThreadOptions,
};

/// Concrete SQLite store owned by Relay.
///
/// This file is the shared Store interface. The catalog implementation fills in these
/// operations; Relay's runtime and facade only use this interface.
pub struct Store {
    conn: Mutex<Connection>,
}

const SESSION_COLUMNS: &str = "s.thread_id, s.project_id, s.forked_from, s.created_at, \
    s.archived_at, s.codex_archive_pending, s.missing, s.model_override, s.thinking_override, \
    s.approval_preset, s.plan_mode, s.last_opened_at";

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
    })
}

fn project_from_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        path: row.get(1)?,
        display_name: row.get(2)?,
        added_at: row.get(3)?,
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
        let mut conn = Connection::open(path)?;
        migrations::configure(&conn, false)?;
        migrations::apply(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let mut conn = Connection::open_in_memory()?;
        migrations::configure(&conn, true)?;
        migrations::apply(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn schema_version(&self) -> CoreResult<i64> {
        let conn = self.conn.lock();
        Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    pub fn list_projects(&self) -> CoreResult<Vec<Project>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, path, display_name, added_at FROM projects \
             WHERE removed_at IS NULL ORDER BY added_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], project_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_project(&self, id: i64) -> CoreResult<Project> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT id, path, display_name, added_at FROM projects \
             WHERE id = ?1 AND removed_at IS NULL",
            params![id],
            project_from_row,
        )
        .optional()?
        .ok_or_else(|| CoreError::new(codes::PROJECT_NOT_FOUND, "Project was not found"))
    }

    pub fn find_project_by_path(&self, normalized_path: &str) -> CoreResult<Option<Project>> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(
                "SELECT id, path, display_name, added_at FROM projects \
                 WHERE path = ?1 AND removed_at IS NULL",
                params![normalized_path],
                project_from_row,
            )
            .optional()?)
    }

    pub fn add_project(
        &self,
        normalized_path: &str,
        display_name: &str,
        now: i64,
    ) -> CoreResult<Project> {
        let conn = self.conn.lock();
        let existing: Option<(i64, i64)> = conn
            .query_row(
                "SELECT id, added_at FROM projects WHERE path = ?1",
                params![normalized_path],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        if let Some((id, added_at)) = existing {
            conn.execute(
                "UPDATE projects SET display_name = ?1, removed_at = NULL WHERE id = ?2",
                params![display_name, id],
            )?;
            return Ok(Project {
                id,
                path: normalized_path.to_string(),
                display_name: display_name.to_string(),
                added_at,
            });
        }

        conn.execute(
            "INSERT INTO projects (path, display_name, added_at) VALUES (?1, ?2, ?3)",
            params![normalized_path, display_name, now],
        )?;
        Ok(Project {
            id: conn.last_insert_rowid(),
            path: normalized_path.to_string(),
            display_name: display_name.to_string(),
            added_at: now,
        })
    }

    pub fn rename_project(&self, id: i64, display_name: &str) -> CoreResult<Project> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE projects SET display_name = ?1 WHERE id = ?2 AND removed_at IS NULL",
            params![display_name, id],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::PROJECT_NOT_FOUND,
                "Project was not found",
            ));
        }
        conn.query_row(
            "SELECT id, path, display_name, added_at FROM projects WHERE id = ?1",
            params![id],
            project_from_row,
        )
        .map_err(CoreError::from)
    }

    pub fn remove_project(&self, id: i64) -> CoreResult<()> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE projects SET removed_at = ?1 WHERE id = ?2 AND removed_at IS NULL",
            params![now_ms(), id],
        )?;
        if changed == 0 {
            return Err(CoreError::new(
                codes::PROJECT_NOT_FOUND,
                "Project was not found",
            ));
        }
        Ok(())
    }

    pub fn insert_session(&self, session: &Session) -> CoreResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO sessions (\
                thread_id, project_id, forked_from, created_at, archived_at, \
                codex_archive_pending, missing, model_override, thinking_override, \
                approval_preset, plan_mode, last_opened_at\
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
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
            ],
        )?;
        Ok(())
    }

    pub fn get_session(&self, thread_id: &str) -> CoreResult<Option<Session>> {
        let conn = self.conn.lock();
        let sql = format!("SELECT {SESSION_COLUMNS} FROM sessions s WHERE s.thread_id = ?1");
        Ok(conn
            .query_row(&sql, params![thread_id], session_from_row)
            .optional()?)
    }

    pub fn get_session_with_project(
        &self,
        thread_id: &str,
    ) -> CoreResult<Option<(Session, Project)>> {
        let conn = self.conn.lock();
        let sql = format!(
            "SELECT {SESSION_COLUMNS}, p.id, p.path, p.display_name, p.added_at \
             FROM sessions s JOIN projects p ON p.id = s.project_id \
             WHERE s.thread_id = ?1 AND p.removed_at IS NULL"
        );
        Ok(conn
            .query_row(&sql, params![thread_id], |row| {
                let session = session_from_row(row)?;
                let project = Project {
                    id: row.get(12)?,
                    path: row.get(13)?,
                    display_name: row.get(14)?,
                    added_at: row.get(15)?,
                };
                Ok((session, project))
            })
            .optional()?)
    }

    pub fn list_sessions(
        &self,
        project_id: Option<i64>,
        include_archived: bool,
    ) -> CoreResult<Vec<Session>> {
        let conn = self.conn.lock();
        let archived_clause = if include_archived {
            ""
        } else {
            " AND s.archived_at IS NULL"
        };

        if let Some(project_id) = project_id {
            let sql = format!(
                "SELECT {SESSION_COLUMNS} FROM sessions s \
                 JOIN projects p ON p.id = s.project_id \
                 WHERE s.project_id = ?1 AND p.removed_at IS NULL{archived_clause} \
                 ORDER BY COALESCE(s.last_opened_at, s.created_at) DESC, s.thread_id ASC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![project_id], session_from_row)?;
            return Ok(rows.collect::<Result<Vec<_>, _>>()?);
        }

        let sql = format!(
            "SELECT {SESSION_COLUMNS} FROM sessions s \
             JOIN projects p ON p.id = s.project_id \
             WHERE p.removed_at IS NULL{archived_clause} \
             ORDER BY COALESCE(s.last_opened_at, s.created_at) DESC, s.thread_id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], session_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_project_sessions(&self, project_id: i64) -> CoreResult<Vec<Session>> {
        let conn = self.conn.lock();
        let sql = format!(
            "SELECT {SESSION_COLUMNS} FROM sessions s \
             JOIN projects p ON p.id = s.project_id \
             WHERE s.project_id = ?1 AND p.removed_at IS NULL \
             ORDER BY COALESCE(s.last_opened_at, s.created_at) DESC, s.thread_id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![project_id], session_from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_session_archived(
        &self,
        thread_id: &str,
        archived_at: Option<i64>,
    ) -> CoreResult<()> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE sessions SET archived_at = ?1 WHERE thread_id = ?2",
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
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE sessions SET model_override = ?1, thinking_override = ?2, \
             approval_preset = ?3, plan_mode = ?4 WHERE thread_id = ?5",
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
        drop(conn);
        self.get_session(thread_id)?
            .ok_or_else(|| CoreError::new(codes::SESSION_NOT_FOUND, "Thread was not found"))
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
        tx.execute(
            "DELETE FROM sessions WHERE thread_id = ?1",
            params![thread_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_draft(&self, project_id: i64) -> CoreResult<Option<Draft>> {
        let conn = self.conn.lock();
        let row: Option<(String, String, Option<String>, i64)> = conn
            .query_row(
                "SELECT text, attachments_json, options_json, updated_at FROM drafts WHERE project_id = ?1",
                params![project_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        row.map(|(text, attachments_json, options_json, updated_at)| {
            Ok(Draft {
                project_id,
                text,
                attachments: decode_attachments(&attachments_json)?,
                options: options_json
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?,
                updated_at,
            })
        })
        .transpose()
    }

    pub fn save_draft(&self, project_id: i64, input: DraftInput, now: i64) -> CoreResult<Draft> {
        let DraftInput {
            text,
            attachments,
            options,
        } = input;
        let json = encode_attachments(&attachments)?;
        let options = (!options.is_default()).then_some(options);
        let options_json = options.as_ref().map(serde_json::to_string).transpose()?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO drafts (project_id, text, attachments_json, options_json, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(project_id) DO UPDATE SET \
                text = excluded.text, \
                attachments_json = excluded.attachments_json, \
                options_json = excluded.options_json, \
                updated_at = excluded.updated_at",
            params![project_id, text, json, options_json, now],
        )?;
        Ok(Draft {
            project_id,
            text,
            attachments,
            options,
            updated_at: now,
        })
    }

    pub(crate) fn clear_submitted_draft(&self, draft: &Draft) -> CoreResult<()> {
        // A new editor can save a different draft while Codex starts the first turn.
        self.conn.lock().execute(
            "DELETE FROM drafts WHERE project_id = ?1 AND updated_at = ?2
             AND text = ?3 AND attachments_json = ?4 AND options_json IS ?5",
            params![
                draft.project_id,
                draft.updated_at,
                draft.text,
                encode_attachments(&draft.attachments)?,
                draft
                    .options
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?
            ],
        )?;
        Ok(())
    }

    pub fn clear_draft(&self, project_id: i64) -> CoreResult<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM drafts WHERE project_id = ?1",
            params![project_id],
        )?;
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

        let mut settings = AppSettings::default();
        if let Some(value) = values.get("theme") {
            settings.theme = theme_from_str(value);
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
        Ok(settings)
    }

    pub fn update_settings(&self, update: &SettingsUpdate) -> CoreResult<AppSettings> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;

        if let Some(theme) = update.theme {
            set_setting(&tx, "theme", theme_to_str(theme))?;
        }
        if let Some(language) = update.language {
            set_setting(&tx, "language", language_to_str(language))?;
        }
        if let Some(preset) = update.default_approval_preset {
            set_setting(
                &tx,
                "default_approval_preset",
                approval_preset_to_str(preset),
            )?;
        }

        if update.clear_codex_path {
            delete_setting(&tx, "codex_path")?;
        } else if let Some(path) = &update.codex_path {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                delete_setting(&tx, "codex_path")?;
            } else {
                set_setting(&tx, "codex_path", trimmed)?;
            }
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
            }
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
