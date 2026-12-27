use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use super::{Store, now_ms};
use crate::core::directories::{
    default_project_name, directory_available, is_same_path, normalize_directory,
    normalize_project_folder,
};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{
    ConversationTarget, Directory, DirectorySource, Project, ProjectAddResult, ProjectFolder,
    ProjectRestoreCandidate, ProjectSettingsUpdate, SessionLocation, SessionScope,
};

fn missing_project() -> CoreError {
    CoreError::new(codes::PROJECT_NOT_FOUND, "Project was not found")
}

fn project(conn: &Connection, id: i64) -> CoreResult<Project> {
    let mut project = conn.query_row(
        "SELECT display_name, added_at, sort_order, removed_at, primary_folder_id, folder_revision
         FROM projects WHERE id = ?1 AND removed_at IS NULL",
        [id],
        |row| Ok(Project {
            id,
            display_name: row.get(0)?,
            added_at: row.get(1)?,
            sort_order: row.get(2)?,
            removed_at: row.get(3)?,
            primary_folder_id: row.get(4)?,
            folder_revision: row.get(5)?,
            folders: Vec::new(),
        }),
    ).optional()?.ok_or_else(missing_project)?;
    let mut stmt = conn.prepare_cached(
        "SELECT id, path FROM project_folders WHERE project_id = ?1 ORDER BY rowid",
    )?;
    project.folders = stmt
        .query_map([id], |row| {
            Ok(ProjectFolder {
                id: row.get(0)?,
                project_id: id,
                path: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(project)
}

fn insert_folder(conn: &Connection, project_id: i64, id: &str, path: &str) -> CoreResult<()> {
    let added = conn.execute(
        "INSERT INTO project_folders(id, project_id, path) VALUES (?1, ?2, ?3)
         ON CONFLICT(project_id, path) DO NOTHING",
        params![id, project_id, path],
    )?;
    if added == 0 {
        return Err(CoreError::new(
            codes::PROJECT_ALREADY_EXISTS,
            "Folder already belongs to this project",
        ));
    }
    Ok(())
}

impl Store {
    pub fn list_projects(&self) -> CoreResult<Vec<Project>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id FROM projects WHERE removed_at IS NULL ORDER BY sort_order DESC, id DESC",
        )?;
        stmt.query_map([], |row| row.get(0))?
            .map(|id| project(&conn, id?))
            .collect()
    }

    pub fn get_project(&self, id: i64) -> CoreResult<Project> {
        project(&self.conn.lock(), id)
    }

    /// Only a unique removed primary can be restored implicitly. Recheck an
    /// explicit choice in the same transaction as restoration, even if the
    /// other candidates have since disappeared.
    pub fn add_project(
        &self,
        path: &str,
        display_name: Option<&str>,
        restore_project_id: Option<i64>,
        now: i64,
    ) -> CoreResult<ProjectAddResult> {
        let display_name = display_name.map(str::trim).filter(|name| !name.is_empty());
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let path = normalize_directory(path)?;
        let candidates = tx
            .prepare(
                "SELECT p.id, p.display_name, p.removed_at FROM projects p
             JOIN project_folders f ON f.id = p.primary_folder_id
             WHERE f.path = ?1 AND p.removed_at IS NOT NULL
             ORDER BY p.removed_at DESC, p.id DESC",
            )?
            .query_map([&path], |row| {
                Ok(ProjectRestoreCandidate {
                    id: row.get(0)?,
                    display_name: row.get(1)?,
                    removed_at: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let removed = match (restore_project_id, candidates.as_slice()) {
            (Some(id), matches) if matches.iter().any(|item| item.id == id) => Some(id),
            (Some(_), _) => return Err(missing_project()),
            (None, []) => None,
            (None, [only]) => Some(only.id),
            (None, _) => return Ok(ProjectAddResult::ChooseRestore { candidates }),
        };
        let id = if let Some(id) = removed {
            tx.execute(
                "UPDATE projects SET removed_at = NULL, display_name = COALESCE(?1, display_name) WHERE id = ?2",
                params![display_name, id],
            )?;
            id
        } else {
            let primary = Uuid::new_v4().to_string();
            let display_name = display_name
                .map(str::to_owned)
                .unwrap_or_else(|| default_project_name(&path));
            tx.execute(
                "INSERT INTO projects(display_name, added_at, sort_order, primary_folder_id)
                        SELECT ?1, ?2, COALESCE(MAX(sort_order), 0) + 1, ?3 FROM projects",
                params![display_name, now, primary],
            )?;
            let id = tx.last_insert_rowid();
            insert_folder(&tx, id, &primary, &path)?;
            id
        };
        let project = project(&tx, id)?;
        tx.commit()?;
        Ok(ProjectAddResult::Added { project })
    }

    pub fn add_project_folder(&self, id: i64, path: &str) -> CoreResult<Project> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let path = normalize_directory(path)?;
        if tx.execute("UPDATE projects SET folder_revision = folder_revision + 1 WHERE id = ?1 AND removed_at IS NULL", [id])? == 0 {
            return Err(missing_project());
        }
        insert_folder(&tx, id, &Uuid::new_v4().to_string(), &path)?;
        let result = project(&tx, id)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn set_primary_folder(&self, id: i64, folder_id: &str) -> CoreResult<Project> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let current = project(&tx, id)?;
        if !current.folders.iter().any(|f| f.id == folder_id) {
            return Err(CoreError::invalid_request(
                "Primary folder must belong to the project",
            ));
        }
        tx.execute(
            "UPDATE projects SET primary_folder_id = ?1, folder_revision = folder_revision + 1
                    WHERE id = ?2 AND primary_folder_id <> ?1",
            params![folder_id, id],
        )?;
        let result = project(&tx, id)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn rename_project(&self, id: i64, display_name: &str) -> CoreResult<Project> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE projects SET display_name = ?1 WHERE id = ?2 AND removed_at IS NULL",
            params![display_name, id],
        )?;
        project(&conn, id)
    }

    /// Replace the complete project settings atomically. Existing folder ids
    /// are preserved so primary switches and relocations remain stable; new
    /// folders get new ids. Any invalid path, duplicate or stale revision
    /// rolls the whole save back without touching the previous configuration.
    pub fn update_project_settings(&self, update: &ProjectSettingsUpdate) -> CoreResult<Project> {
        let display_name = update.display_name.trim();
        if display_name.is_empty() {
            return Err(CoreError::invalid_request(
                "Project display name must not be empty",
            ));
        }
        if update.folders.is_empty() {
            return Err(CoreError::invalid_request(
                "A project must keep at least one folder",
            ));
        }
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = project(&tx, update.project_id)?;
        if current.folder_revision != update.expected_folder_revision {
            return Err(CoreError::new(
                codes::PROJECT_CONFLICT,
                "Project folders changed while editing",
            )
            .with_detail(format!(
                "expected revision {}, current revision {}",
                update.expected_folder_revision, current.folder_revision
            )));
        }

        let primary_count = update
            .folders
            .iter()
            .filter(|folder| folder.primary)
            .count();
        if primary_count != 1 {
            return Err(CoreError::invalid_request(
                "Exactly one primary folder must be selected",
            ));
        }
        let mut seen_ids = HashSet::new();
        let mut final_folders = Vec::with_capacity(update.folders.len());
        let mut primary_id = None;
        for edit in &update.folders {
            let path = normalize_project_folder(&edit.path)?;
            let id = match &edit.id {
                Some(id) => {
                    let stored = current
                        .folders
                        .iter()
                        .find(|folder| &folder.id == id)
                        .ok_or_else(|| {
                            CoreError::invalid_request("Folder does not belong to this project")
                        })?;
                    if is_same_path(&stored.path, &edit.path) && !is_same_path(&stored.path, &path)
                    {
                        return Err(CoreError::new(
                            codes::PROJECT_PATH_INVALID,
                            "Project folder has changed. Locate the folder to continue.",
                        )
                        .with_detail(&stored.path));
                    }
                    if !seen_ids.insert(id.clone()) {
                        return Err(CoreError::invalid_request(
                            "Folder appears more than once in project settings",
                        ));
                    }
                    id.clone()
                }
                None => {
                    let id = Uuid::new_v4().to_string();
                    seen_ids.insert(id.clone());
                    id
                }
            };
            if final_folders
                .iter()
                .any(|existing: &ProjectFolder| is_same_path(&existing.path, &path))
            {
                return Err(CoreError::new(
                    codes::PROJECT_ALREADY_EXISTS,
                    "Folder already belongs to this project",
                )
                .with_detail(path));
            }
            if edit.primary {
                primary_id = Some(id.clone());
            }
            final_folders.push(ProjectFolder {
                id,
                project_id: update.project_id,
                path,
            });
        }
        let primary_id = primary_id.ok_or_else(|| {
            CoreError::invalid_request("Exactly one primary folder must be selected")
        })?;
        let changed = current.primary_folder_id != primary_id
            || final_folders.len() != current.folders.len()
            || final_folders
                .iter()
                .zip(current.folders.iter())
                .any(|(folder, existing)| folder.id != existing.id || folder.path != existing.path);
        let next_revision = if changed {
            current.folder_revision + 1
        } else {
            current.folder_revision
        };

        // Replace the folder rows within this transaction so path swaps and
        // relocations never trip the per-project unique path constraint.
        tx.execute(
            "DELETE FROM project_folders WHERE project_id = ?1",
            [update.project_id],
        )?;
        for folder in &final_folders {
            tx.execute(
                "INSERT INTO project_folders(id, project_id, path) VALUES (?1, ?2, ?3)",
                params![folder.id, update.project_id, folder.path],
            )?;
        }
        let updated = tx.execute(
            "UPDATE projects SET display_name = ?1, primary_folder_id = ?2, folder_revision = ?3
             WHERE id = ?4 AND folder_revision = ?5",
            params![
                display_name,
                primary_id,
                next_revision,
                update.project_id,
                update.expected_folder_revision
            ],
        )?;
        if updated == 0 {
            return Err(CoreError::new(
                codes::PROJECT_CONFLICT,
                "Project folders changed while editing",
            ));
        }
        let saved = project(&tx, update.project_id)?;
        tx.commit()?;
        Ok(saved)
    }

    pub fn remove_project(&self, id: i64) -> CoreResult<()> {
        if self.conn.lock().execute(
            "UPDATE projects SET removed_at = ?1 WHERE id = ?2 AND removed_at IS NULL",
            params![now_ms(), id],
        )? == 0
        {
            return Err(missing_project());
        }
        Ok(())
    }

    pub(super) fn check_working_path(conn: &Connection, path: &std::path::Path) -> CoreResult<()> {
        let root = conn
            .query_row(
                "SELECT value FROM settings WHERE key='independent_root'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(Into::into);
        let database_dir = conn
            .path()
            .and_then(|p| std::path::Path::new(p).parent().map(ToOwned::to_owned));
        crate::core::directories::check_working_path(
            path,
            root,
            database_dir,
            super::home::protected_paths(conn)?,
        )
    }

    pub fn register_directory(&self, path: &str, source: DirectorySource) -> CoreResult<Directory> {
        use super::independent::{Destination, check_isolation};
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let path = normalize_directory(path)?;
        check_isolation(&tx, std::path::Path::new(&path), Destination::Registration)?;
        let directory = Self::insert_directory_in(&tx, path, source, None)?;
        tx.commit()?;
        Ok(directory)
    }

    pub(super) fn insert_directory_in(
        conn: &Connection,
        path: String,
        source: DirectorySource,
        identity: Option<String>,
    ) -> CoreResult<Directory> {
        let origin = match source {
            DirectorySource::Relay => "relay",
            DirectorySource::User => "user",
        };
        conn.execute(
            "INSERT INTO directories(path, source, identity) VALUES (?1, ?2, ?3)",
            params![path, origin, identity],
        )?;
        Ok(Directory {
            id: conn.last_insert_rowid(),
            path,
            source,
            identity,
        })
    }

    pub fn get_directory(&self, id: i64) -> CoreResult<Directory> {
        let conn = self.conn.lock();
        let (path, source, identity): (String, String, Option<String>) = conn.query_row(
            "SELECT path, source, identity FROM directories WHERE id = ?1 AND trashed=0",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let source = match source.as_str() {
            "relay" => DirectorySource::Relay,
            "user" => DirectorySource::User,
            _ => return Err(CoreError::internal("Unknown directory source")),
        };
        Ok(Directory {
            id,
            path,
            source,
            identity,
        })
    }

    pub fn resolve_target(
        &self,
        target: &ConversationTarget,
    ) -> CoreResult<Option<SessionLocation>> {
        let project_id = match target {
            ConversationTarget::NewIndependent => {
                return self
                    .draft_directory_id()?
                    .map(|id| self.directory_location(id))
                    .transpose();
            }
            ConversationTarget::NewProject { project_id } => *project_id,
            ConversationTarget::Session { thread_id } => {
                let session = self.visible_session(thread_id)?;
                if let Some(id) = session.directory_id {
                    return self.directory_location(id).map(Some);
                }
                session
                    .project_id
                    .ok_or_else(|| CoreError::internal("Session has no owner"))?
            }
        };
        let project = self.get_project(project_id)?;
        let cwd = project
            .primary_folder()
            .ok_or_else(|| CoreError::internal("Missing primary folder"))?
            .path
            .clone();
        let roots: Vec<String> = project
            .folders
            .into_iter()
            .map(|folder| folder.path)
            .collect();
        let (available_roots, unavailable_roots) = roots
            .iter()
            .cloned()
            .partition::<Vec<_>, _>(|root| directory_available(root));
        Ok(Some(SessionLocation {
            scope: SessionScope::Project { project_id },
            cwd,
            roots,
            available_roots,
            unavailable_roots,
            folder_revision: Some(project.folder_revision),
            directory: None,
        }))
    }

    pub fn directory_location(&self, id: i64) -> CoreResult<SessionLocation> {
        let directory = self.get_directory(id)?;
        let mut location = SessionLocation {
            scope: SessionScope::Independent,
            cwd: directory.path.clone(),
            roots: vec![directory.path.clone()],
            available_roots: Vec::new(),
            unavailable_roots: Vec::new(),
            directory: Some(directory),
            folder_revision: None,
        };
        if location.checked_cwd().is_ok() {
            location.available_roots.push(location.cwd.clone());
        } else {
            location.unavailable_roots.push(location.cwd.clone());
        }
        Ok(location)
    }
}
