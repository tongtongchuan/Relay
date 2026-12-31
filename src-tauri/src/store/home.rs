//! The desktop launcher needs its preferences before it can open a catalog.
//! Attach those preferences to the selected catalog so a settings update uses
//! one connection and a single transaction, even when it touches both scopes.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::{DATABASE_FILENAME, Store};
use crate::core::directories::{
    ActiveHome, directory_available, directory_identity, is_same_path, normalize_directory,
};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{CodexHome, CodexHomeSource};

const PREFERENCES: &str = "relay-preferences.sqlite3";
const GLOBAL_KEYS: [&str; 6] = [
    "codex_home",
    "codex_path",
    "theme",
    "language",
    "source_editor",
    "notifications",
];

fn catalog_path(home: &Path) -> PathBuf {
    home.join("relay").join(DATABASE_FILENAME)
}

fn invalid(path: &str) -> CoreError {
    CoreError::new(codes::CODEX_HOME_INVALID, "Invalid CODEX_HOME directory").with_detail(path)
}

pub(super) fn validate_override(input: &str) -> CoreResult<Option<String>> {
    // Whitespace alone clears the preference. Spaces in a name, including
    // the last component, can distinguish two different directories.
    if input.trim().is_empty() {
        return Ok(None);
    }
    let path = crate::codex::resolver::expand_tilde(input);
    if !path.is_absolute() {
        return Err(invalid(input));
    }
    normalize_directory(path.to_str().ok_or_else(|| invalid(input))?)
        .map(Some)
        .map_err(|_| invalid(input))
}

fn resolve(
    custom: Option<&str>,
    env: Option<PathBuf>,
    default: Option<PathBuf>,
) -> CoreResult<CodexHome> {
    let (path, source) = if let Some(path) = custom {
        (PathBuf::from(path), CodexHomeSource::Custom)
    } else if let Some(path) = env.filter(|p| !p.as_os_str().is_empty()) {
        (path, CodexHomeSource::Environment)
    } else {
        (
            default.ok_or_else(|| invalid("~/.codex"))?,
            CodexHomeSource::Default,
        )
    };
    Ok(CodexHome {
        path: path
            .into_os_string()
            .into_string()
            .map_err(|p| invalid(&p.to_string_lossy()))?,
        source,
    })
}

fn configured_home(custom: Option<&str>) -> CoreResult<CodexHome> {
    resolve(
        custom,
        std::env::var_os("CODEX_HOME").map(PathBuf::from),
        dirs::home_dir().map(|p| p.join(".codex")),
    )
}

pub(super) fn next_home(active: &CodexHome, custom: Option<&str>) -> CodexHome {
    if custom.is_none() && active.source != CodexHomeSource::Custom {
        return active.clone();
    }
    configured_home(custom).unwrap_or_else(|_| CodexHome {
        path: "~/.codex".into(),
        source: CodexHomeSource::Default,
    })
}

pub(super) fn load_preferences(
    conn: &Connection,
    values: &mut HashMap<String, String>,
) -> CoreResult<()> {
    // A catalog brought from another machine must never choose a CLI to run.
    for key in GLOBAL_KEYS {
        values.remove(key);
    }
    let mut stmt = conn.prepare("SELECT key, value FROM global.preferences")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (key, value) = row?;
        if GLOBAL_KEYS.contains(&key.as_str()) {
            values.insert(key, value);
        }
    }
    Ok(())
}

pub(super) fn write_preference(
    conn: &Connection,
    key: &str,
    value: Option<&str>,
) -> CoreResult<()> {
    if let Some(value) = value {
        conn.execute(
            "INSERT OR REPLACE INTO global.preferences(key, value) VALUES(?1, ?2)",
            params![key, value],
        )?;
    } else {
        conn.execute("DELETE FROM global.preferences WHERE key=?1", [key])?;
    }
    Ok(())
}

pub(crate) enum Selection {
    Saved,
    Choose(PathBuf),
    Reset,
}

impl Store {
    pub(crate) fn active_home(&self) -> Option<&ActiveHome> {
        self.active_home.as_ref()
    }

    pub(crate) fn open_desktop(data: &Path, selection: Selection) -> CoreResult<Self> {
        std::fs::create_dir_all(data)?;
        let prefs = data.join(PREFERENCES);
        let prefs = prefs
            .to_str()
            .ok_or_else(|| invalid(&prefs.to_string_lossy()))?;
        let global = Connection::open(prefs)?;
        global.execute_batch(
            "CREATE TABLE IF NOT EXISTS preferences(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS homes(path TEXT PRIMARY KEY);",
        )?;
        let custom: Option<String> = match &selection {
            Selection::Saved => global
                .query_row(
                    "SELECT value FROM preferences WHERE key='codex_home'",
                    [],
                    |row| row.get(0),
                )
                .optional()?,
            Selection::Choose(path) => Some(
                path.to_str()
                    .ok_or_else(|| invalid(&path.to_string_lossy()))?
                    .to_owned(),
            ),
            Selection::Reset => None,
        };
        let home = configured_home(custom.as_deref())?;
        let database = catalog_path(Path::new(&home.path));
        Self::open_home(&global, home, selection).map_err(|mut error| {
            if error.code == codes::CODEX_HOME_INVALID {
                return error;
            }
            let detail = error.detail.take().unwrap_or_default();
            error.with_detail(format!("{}\n{detail}", database.display()))
        })
    }

    fn open_home(
        global: &Connection,
        mut home: CodexHome,
        selection: Selection,
    ) -> CoreResult<Self> {
        let prefs = global
            .path()
            .ok_or_else(|| CoreError::internal("Missing preferences path"))?;
        let homes = global
            .prepare("SELECT path FROM homes")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let path = Path::new(&home.path);
        if !path.is_absolute() {
            return Err(invalid(&home.path));
        }
        let registered = homes.contains(&home.path);
        if !registered && home.source == CodexHomeSource::Default && !path.try_exists()? {
            create_private_dir(path)?;
        }
        let canonical = normalize_directory(&home.path).map_err(|_| invalid(&home.path))?;
        // Saved overrides were canonicalized at selection, even when this
        // is the first launch on that home. Never follow a later redirect.
        let saved_custom =
            matches!(selection, Selection::Saved) && home.source == CodexHomeSource::Custom;
        if (registered || saved_custom)
            && (!is_same_path(&home.path, &canonical) || path.is_symlink())
        {
            return Err(invalid(&home.path));
        }
        let update_spelling = saved_custom && home.path != canonical;
        home.path = canonical;
        let active = ActiveHome::pin(home.clone())?;
        // A case-only rename can change the canonical spelling without
        // changing the directory. Do not merge distinct case-sensitive homes.
        let aliases: Vec<_> = homes
            .iter()
            .filter(|name| {
                **name != home.path && active.matches_directory(name) && directory_available(name)
            })
            .collect();
        let known = registered || homes.contains(&home.path) || !aliases.is_empty();
        let database = catalog_path(Path::new(&home.path));
        let directory = database.parent().expect("catalog has a relay directory");
        if !known && !directory.try_exists()? {
            create_private_dir(directory)?;
        }
        // A redirected catalog could reconcile another home's sessions.
        if !directory.symlink_metadata()?.is_dir() || database.is_symlink() {
            return Err(invalid(&home.path));
        }
        // Never recreate a known catalog, even if the file disappears between
        // checking the parent folder and opening SQLite.
        let connection = if known {
            let connection =
                Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            if connection.pragma_query_one::<i64>(None, "user_version")? == 0 {
                return Err(CoreError::internal(
                    "The registered Relay database is empty or invalid",
                ));
            }
            connection
        } else {
            Connection::open(&database)?
        };
        let mut store = Self::from_connection(connection)?;
        active.check()?;
        store.active_home = Some(active);
        store
            .conn
            .get_mut()
            .execute("ATTACH DATABASE ?1 AS global", [prefs])?;
        // Check persisted values (including serialized UI state) before
        // committing a recovery choice. Schema validation alone cannot do this.
        store.get_settings()?;
        let tx = store.conn.get_mut().transaction()?;
        for alias in aliases {
            tx.execute("DELETE FROM global.homes WHERE path=?1", [alias])?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO global.homes(path) VALUES(?1)",
            [&home.path],
        )?;
        // A failed recovery attempt must leave the previous selection intact.
        match selection {
            Selection::Saved if !update_spelling => {}
            Selection::Saved | Selection::Choose(_) => {
                write_preference(&tx, "codex_home", Some(&home.path))?
            }
            Selection::Reset => write_preference(&tx, "codex_home", None)?,
        }
        tx.commit()?;
        Ok(store)
    }
}

fn create_private_dir(path: &Path) -> CoreResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir(path)?;
    Ok(())
}

/// Protect the app data directory and past, current and pending homes.
pub(super) fn protected_paths(conn: &Connection) -> CoreResult<Vec<PathBuf>> {
    let prefs: Option<String> = conn
        .query_row(
            "SELECT file FROM pragma_database_list WHERE name='global'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(prefs) = prefs else {
        return Ok(Vec::new());
    };
    let mut paths = Vec::new();
    if let Some(parent) = Path::new(&prefs).parent() {
        paths.push(parent.to_owned());
    }
    let mut stmt = conn.prepare(
        "SELECT path FROM global.homes
         UNION SELECT value FROM global.preferences WHERE key='codex_home'",
    )?;
    for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
        paths.push(PathBuf::from(row?));
    }
    Ok(paths)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CatalogCheck {
    Workspace,
    Trash,
}

/// A home selected for the next launch may already contain a catalog from
/// another installation. Inspect it read-only without creating a fresh one.
/// An unavailable past home must not prevent manual workspace recovery, but
/// recycling files requires checking every previously opened catalog.
pub(super) fn visit_other_catalogs(
    conn: &Connection,
    check: CatalogCheck,
    mut visit: impl FnMut(&Connection) -> CoreResult<()>,
) -> CoreResult<()> {
    if !conn
        .prepare("SELECT 1 FROM pragma_database_list WHERE name='global'")?
        .exists([])?
    {
        return Ok(());
    }
    let custom: Option<String> = conn
        .query_row(
            "SELECT value FROM global.preferences WHERE key='codex_home'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    // An inherited home may be an alias of the active catalog. Compare its
    // canonical path so we never check that catalog against itself.
    let pending = configured_home(custom.as_deref())?;
    let pending = Path::new(&pending.path).is_absolute().then(|| {
        if pending.source == CodexHomeSource::Custom {
            pending.path
        } else {
            normalize_directory(&pending.path).unwrap_or(pending.path)
        }
    });
    let mut homes = conn.prepare(
        "SELECT path, 1 FROM global.homes
         UNION ALL SELECT ?1, 0 WHERE ?1 IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM global.homes WHERE path=?1)",
    )?;
    let rows = homes.query_map([pending], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
    })?;
    // SQLite and the filesystem may report different casing for the same
    // directory. Never reopen our own catalog to check our own reservation.
    let mut seen = HashSet::new();
    if let Some(current) = conn
        .path()
        .and_then(|p| Path::new(p).parent())
        .and_then(Path::parent)
    {
        seen.insert(directory_identity(current)?.record());
    }
    for row in rows {
        let (home, known) = row?;
        let db = catalog_path(Path::new(&home));
        if conn.path().is_some_and(|current| Path::new(current) == db) {
            continue;
        }
        // A never-opened home with no catalog has no workspace claims.
        // For trash, propagate access errors rather than assuming absence.
        if check == CatalogCheck::Workspace && !db.is_file() {
            continue;
        }
        let redirected = db.is_symlink() || db.parent().is_some_and(Path::is_symlink);
        if !known && !redirected && !db.try_exists()? {
            continue;
        }
        if redirected || !directory_available(&home) {
            if check == CatalogCheck::Workspace {
                continue;
            }
            return Err(invalid(&home));
        }
        if !seen.insert(directory_identity(Path::new(&home))?.record()) {
            continue;
        }
        let result = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(CoreError::from)
            .and_then(|other| visit(&other));
        if let Err(error) = result {
            // Only failures reading a foreign database are recoverable. A
            // workspace conflict in any readable catalog must still win.
            if check == CatalogCheck::Workspace && error.code == codes::STORE_ERROR {
                log::warn!("Skipping unreadable Relay catalog in {home}: {error}");
                continue;
            }
            return Err(error);
        }
    }
    Ok(())
}

pub(super) fn check_other_catalogs(conn: &Connection, target: &Path) -> CoreResult<()> {
    visit_other_catalogs(conn, CatalogCheck::Trash, |other| {
        super::trash::check_overlaps(other, target, None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{
        ApprovalPreset, ConversationTarget, DraftInput, Language, SettingsUpdate, Theme,
    };
    use std::fs;

    fn path(dir: &tempfile::TempDir) -> String {
        normalize_directory(dir.path().to_str().unwrap()).unwrap()
    }

    #[test]
    fn switching_home_on_restart_keeps_only_global_preferences_and_restores_drafts() {
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let old = data.path().join(DATABASE_FILENAME);
        fs::write(&old, "untouched").unwrap();
        let store = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        assert!(a.path().join("relay").join(DATABASE_FILENAME).is_file());
        store.add_project(&path(&project), None, None, 1).unwrap();
        let target = ConversationTarget::project(1);
        let draft = store
            .save_draft(
                &target,
                DraftInput {
                    text: "private".into(),
                    ..Default::default()
                },
                2,
            )
            .unwrap();
        let saved = store
            .update_settings(&SettingsUpdate {
                codex_home: Some(path(&b)),
                notifications: Some(crate::core::model::NotificationSettings {
                    hide_content: true,
                    approval: false,
                    ..Default::default()
                }),
                muted_project_ids: Some(vec![1]),
                theme: Some(Theme::Dark),
                language: Some(Language::ZhCn),
                codex_path: Some("my-cli".into()),
                source_editor: Some(crate::core::model::SourceEditor::Cursor),
                default_approval_preset: Some(ApprovalPreset::FullAccess),
                independent_root: Some(path(&project)),
                last_project_id: Some(1),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(saved.active_codex_home.unwrap().path, path(&a));
        assert_eq!(saved.next_codex_home.unwrap().path, path(&b));
        assert!(!b.path().join("relay").exists());
        assert!(Store::check_working_path(&store.conn.lock(), Path::new(&path(&b))).is_err());
        assert_eq!(store.get_draft(&target).unwrap().as_ref(), Some(&draft));
        drop(store);

        let store = Store::open_desktop(data.path(), Selection::Saved).unwrap();
        let other = store.get_settings().unwrap();
        assert_eq!(other.active_codex_home.as_ref().unwrap().path, path(&b));
        assert_eq!(other.active_codex_home, other.next_codex_home);
        assert!(other.notifications.hide_content);
        assert!(!other.notifications.approval);
        assert!(other.notifications.turn_completed);
        assert!(other.muted_project_ids.is_empty());
        assert_eq!(other.theme, Theme::Dark);
        assert_eq!(other.language, Language::ZhCn);
        assert_eq!(other.codex_path.as_deref(), Some("my-cli"));
        assert_eq!(
            other.source_editor,
            crate::core::model::SourceEditor::Cursor
        );
        assert_eq!(other.default_approval_preset, ApprovalPreset::CodexDefault);
        assert!(other.independent_root.is_none() && other.last_project_id.is_none());
        assert!(store.list_projects().unwrap().is_empty());
        assert!(store.draft_targets().unwrap().is_empty());
        assert!(Store::check_working_path(&store.conn.lock(), Path::new(&path(&a))).is_err());
        assert!(check_other_catalogs(&store.conn.lock(), Path::new(&path(&project))).is_err());
        let unrelated = tempfile::tempdir().unwrap();
        check_other_catalogs(&store.conn.lock(), Path::new(&path(&unrelated))).unwrap();
        store
            .update_settings(&SettingsUpdate {
                codex_home: Some(path(&a)),
                ..Default::default()
            })
            .unwrap();
        drop(store);

        let store = Store::open_desktop(data.path(), Selection::Saved).unwrap();
        assert_eq!(store.list_projects().unwrap().len(), 1);
        assert_eq!(store.get_draft(&target).unwrap(), Some(draft));
        assert_eq!(store.get_settings().unwrap().last_project_id, Some(1));
        assert_eq!(store.get_settings().unwrap().muted_project_ids, vec![1]);
        assert_eq!(fs::read_to_string(old).unwrap(), "untouched");
    }

    #[test]
    fn invalid_paths_roll_back_and_a_broken_catalog_never_overwrites_the_selection() {
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let bad = tempfile::tempdir().unwrap();
        let store = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        let before = store.get_settings().unwrap();
        let missing = bad.path().join("absent");
        let file = bad.path().join("file");
        fs::write(&file, "no").unwrap();
        for input in [
            "relative",
            file.to_str().unwrap(),
            missing.to_str().unwrap(),
        ] {
            let err = store
                .update_settings(&SettingsUpdate {
                    codex_home: Some(input.into()),
                    theme: Some(Theme::Dark),
                    ..Default::default()
                })
                .unwrap_err();
            assert_eq!(err.code, codes::CODEX_HOME_INVALID);
            assert_eq!(store.get_settings().unwrap(), before);
        }
        drop(store);
        fs::create_dir(bad.path().join("relay")).unwrap();
        let db = bad.path().join("relay").join(DATABASE_FILENAME);
        fs::write(&db, "wrong format").unwrap();
        for path in [missing.clone(), bad.path().into()] {
            assert!(Store::open_desktop(data.path(), Selection::Choose(path)).is_err());
        }
        assert!(!missing.exists());
        assert_eq!(fs::read_to_string(db).unwrap(), "wrong format");
        let store = Store::open_desktop(data.path(), Selection::Saved).unwrap();
        assert_eq!(store.get_settings().unwrap(), before);
        drop(store);
        let vanished = a.path().to_owned();
        drop(a);
        assert!(Store::open_desktop(data.path(), Selection::Saved).is_err());
        assert!(!vanished.exists());
        let new = tempfile::tempdir().unwrap();
        let recovered =
            Store::open_desktop(data.path(), Selection::Choose(new.path().into())).unwrap();
        assert_eq!(
            recovered.get_settings().unwrap().codex_home,
            Some(path(&new))
        );
    }

    #[test]
    fn selection_precedence_and_creation_are_explicit() {
        let data = tempfile::tempdir().unwrap();
        let custom = tempfile::tempdir().unwrap();
        let default = data.path().join(".codex");
        let env = data.path().join("env");
        let pick = |input: Option<&str>, env: Option<PathBuf>| {
            resolve(input, env, Some(default.clone())).unwrap()
        };
        let store =
            Store::open_desktop(data.path(), Selection::Choose(custom.path().into())).unwrap();
        assert_eq!(
            pick(Some(&path(&custom)), Some(env.clone())).source,
            CodexHomeSource::Custom
        );
        let cleared = store
            .update_settings(&SettingsUpdate {
                clear_codex_home: true,
                codex_home: Some("invalid".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(cleared.codex_home, None);
        assert_eq!(cleared.active_codex_home.unwrap().path, path(&custom));
        drop(store);
        let prefs = data.path().join(PREFERENCES);
        let global = Connection::open(prefs).unwrap();
        let open = |home| Store::open_home(&global, home, Selection::Reset);
        let inherited = pick(None, Some(env.clone()));
        assert_eq!(inherited.source, CodexHomeSource::Environment);
        assert!(open(inherited.clone()).is_err());
        assert!(!env.exists() && !default.exists());
        fs::create_dir(&env).unwrap();
        drop(open(inherited).unwrap());
        assert!(env.join("relay").join(DATABASE_FILENAME).exists());
        assert!(!default.exists());
        let implicit = pick(None, None);
        assert_eq!(implicit.source, CodexHomeSource::Default);
        let store = open(implicit).unwrap();
        assert!(default.join("relay").join(DATABASE_FILENAME).exists());
        assert!(store.get_settings().unwrap().codex_home.is_none());
        assert_eq!(validate_override("   ").unwrap(), None);
        let user_home = crate::codex::resolver::expand_tilde("~");
        if user_home.is_absolute() && user_home.is_dir() {
            assert_eq!(
                validate_override("~/").unwrap().unwrap(),
                normalize_directory(user_home.to_str().unwrap()).unwrap()
            );
        }
    }

    #[test]
    fn pr35_recover_missing_known_catalog() {
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let store = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        store.add_project(&path(&project), None, None, 1).unwrap();
        assert_eq!(store.list_projects().unwrap().len(), 1);
        drop(store);

        let db = catalog_path(a.path());
        let backup = db.with_extension("bak");
        fs::rename(&db, &backup).unwrap();
        let reopen = || Store::open_desktop(data.path(), Selection::Saved);
        assert!(reopen().is_err());
        assert!(!db.exists());
        fs::write(&db, "").unwrap();
        assert!(reopen().is_err());
        assert_eq!(db.metadata().unwrap().len(), 0);
        fs::remove_file(&db).unwrap();
        fs::rename(&backup, &db).unwrap();
        assert_eq!(reopen().unwrap().list_projects().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn pr35_keep_space_in_picked_path() {
        let a = tempfile::tempdir().unwrap();
        let dir = a.path().join("dev ");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(a.path().join("dev")).unwrap();
        let data = tempfile::tempdir().unwrap();
        let store =
            Store::open_desktop(data.path(), Selection::Choose(a.path().join("dev"))).unwrap();
        store
            .update_settings(&SettingsUpdate {
                codex_home: Some(dir.to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        drop(store);
        let reopened = Store::open_desktop(data.path(), Selection::Saved).unwrap();
        assert_eq!(
            reopened.active_home().unwrap().info.path,
            normalize_directory(dir.to_str().unwrap()).unwrap()
        );
        assert!(catalog_path(&dir).is_file());
    }

    #[cfg(unix)]
    #[test]
    fn rereview_first_launch_must_not_follow_redirected_saved_home() {
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let b = parent.path().join("selected");
        let c = parent.path().join("unrelated");
        fs::create_dir(&b).unwrap();
        fs::create_dir(&c).unwrap();
        let store = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        store
            .update_settings(&SettingsUpdate {
                codex_home: Some(b.to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        drop(store);
        fs::rename(&b, parent.path().join("old")).unwrap();
        std::os::unix::fs::symlink(&c, &b).unwrap();
        let error = Store::open_desktop(data.path(), Selection::Saved)
            .err()
            .unwrap();
        assert_eq!(error.code, codes::CODEX_HOME_INVALID);
        assert!(!c.join("relay").exists());
        // Re-selecting a symlink explicitly is allowed and saves its target.
        let chosen = Store::open_desktop(data.path(), Selection::Choose(b)).unwrap();
        let canonical = normalize_directory(c.to_str().unwrap()).unwrap();
        assert_eq!(chosen.get_settings().unwrap().codex_home, Some(canonical));
        assert!(catalog_path(&c).exists());
    }

    #[test]
    fn rereview_recovery_unrelated_writes_in_good_home() {
        use crate::core::model::SubmissionId;
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let store = Store::open_desktop(data.path(), Selection::Choose(b.path().into())).unwrap();
        let root = SettingsUpdate {
            independent_root: Some(path(&work)),
            ..Default::default()
        };
        store.update_settings(&root).unwrap();
        drop(store);
        drop(Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap());
        fs::write(catalog_path(a.path()), "").unwrap();
        assert!(Store::open_desktop(data.path(), Selection::Saved).is_err());
        let recovered =
            Store::open_desktop(data.path(), Selection::Choose(b.path().into())).unwrap();
        assert!(check_other_catalogs(&recovered.conn.lock(), work.path()).is_err());
        recovered.update_settings(&root).unwrap();
        let allocated = recovered
            .allocate_directory(SubmissionId::new_v4(), "new")
            .unwrap();
        assert!(Path::new(&allocated.cwd).is_dir());
        assert_eq!(fs::metadata(catalog_path(a.path())).unwrap().len(), 0);

        // A broken catalog must not disable conflict checks in a healthy one.
        drop(recovered);
        let c = tempfile::tempdir().unwrap();
        let third = Store::open_desktop(data.path(), Selection::Choose(c.path().into())).unwrap();
        let overlap = third
            .update_settings(&SettingsUpdate {
                independent_root: Some(allocated.cwd),
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(overlap.code, codes::DIRECTORY_OVERLAP);
    }

    #[test]
    fn rereview_case_only_home_rename_does_not_recheck_own_reservation() {
        use crate::core::model::SubmissionId;
        let data = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let old = parent.path().join("profile");
        let new = parent.path().join("Profile");
        fs::create_dir(&old).unwrap();
        let same_home = new.is_dir();
        let store = Store::open_desktop(data.path(), Selection::Choose(old.clone())).unwrap();
        let saved = store.get_settings().unwrap().codex_home.unwrap();
        store
            .update_settings(&SettingsUpdate {
                independent_root: Some(path(&work)),
                ..Default::default()
            })
            .unwrap();
        drop(store);
        if same_home {
            fs::rename(&old, parent.path().join("temporary")).unwrap();
            fs::rename(parent.path().join("temporary"), &new).unwrap();
        } else {
            // Case-sensitive filesystems must keep these two homes distinct.
            fs::create_dir(&new).unwrap();
        }
        let store = Store::open_desktop(data.path(), Selection::Choose(new)).unwrap();
        let count: i64 = store
            .conn
            .lock()
            .query_row("SELECT count(*) FROM global.homes", [], |row| row.get(0))
            .unwrap();
        let settings = store.get_settings().unwrap();
        if same_home {
            assert_eq!(count, 1);
            assert_eq!(settings.independent_root, Some(path(&work)));
            // Simulate a duplicate left in the registry by an earlier launch.
            store
                .conn
                .lock()
                .execute(
                    "INSERT OR IGNORE INTO global.homes(path) VALUES(?1)",
                    [&saved],
                )
                .unwrap();
        } else {
            assert_eq!(count, 2);
            assert!(settings.independent_root.is_none());
            store
                .update_settings(&SettingsUpdate {
                    independent_root: Some(path(&work)),
                    ..Default::default()
                })
                .unwrap();
        }
        let id = SubmissionId::new_v4();
        store.allocate_directory(id, "new conversation").unwrap();
        assert_eq!(
            store.first_start(id).unwrap().unwrap().phase,
            crate::core::model::FirstDelivery::Allocated
        );
    }
}
