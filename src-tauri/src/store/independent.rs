use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, params};

use super::Store;
use crate::core::directories::{
    default_root, directory_error, directory_identity, directory_title, normalize_directory,
};
use crate::core::errors::{CoreError, CoreResult};
use crate::core::model::{
    ApprovalPreset, ConversationTarget, DirectorySource, FirstDelivery, FirstRecovery, Session,
    SessionLocation,
};

pub(crate) struct FirstStart {
    pub phase: FirstDelivery,
    pub directory_id: Option<i64>,
    pub thread_id: Option<String>,
    pub candidate: Option<String>,
    session_approval_preset: Option<ApprovalPreset>,
}

impl FirstStart {
    pub(super) fn recovery(self) -> FirstRecovery {
        FirstRecovery {
            phase: self.phase,
            thread_id: self.thread_id,
            session_approval_preset: self.session_approval_preset,
            can_retry: self.phase.can_retry(),
        }
    }
}

fn phase_name(phase: FirstDelivery) -> &'static str {
    match phase {
        FirstDelivery::Reserved => "reserved",
        FirstDelivery::Allocated => "allocated",
        FirstDelivery::Starting => "starting",
        FirstDelivery::Created => "created",
        FirstDelivery::Uncertain => "uncertain",
        FirstDelivery::Accepted => "accepted",
    }
}

impl Store {
    pub(crate) fn first_start(&self, id: &str) -> CoreResult<Option<FirstStart>> {
        Ok(self.conn.lock().query_row(
            "SELECT json_quote(i.phase), i.directory_id, i.thread_id, i.candidate, s.approval_preset
             FROM independent_starts i LEFT JOIN sessions s ON s.thread_id=i.thread_id
             WHERE i.submission_id=?1",
            [id],
            |row| Ok(FirstStart {
                phase: super::json_column(row, 0)?,
                directory_id: row.get(1)?,
                thread_id: row.get(2)?,
                candidate: row.get(3)?,
                session_approval_preset: row.get::<_, Option<String>>(4)?.as_deref().map(super::approval_preset_from_str),
            }),
        ).optional()?)
    }

    pub(super) fn draft_directory_id(&self) -> CoreResult<Option<i64>> {
        Ok(self.conn.lock().query_row(
            "SELECT directory_id FROM independent_starts JOIN drafts ON submission_id=json_extract(input_json,'$.submissionId')
             WHERE drafts.project_id IS NULL AND drafts.thread_id IS NULL",
            [], |row| row.get(0),
        ).optional()?.flatten())
    }

    pub(crate) fn allocate_directory(&self, id: &str, text: &str) -> CoreResult<SessionLocation> {
        let previous = self.first_start(id)?;
        if let Some(directory_id) = previous.as_ref().and_then(|s| s.directory_id) {
            return self.directory_location(directory_id);
        }
        let reserved = previous.and_then(|s| s.candidate);
        let settings = self.get_settings()?;
        let root = if let Some(path) = &reserved {
            let candidate = Path::new(path);
            // A crash between mkdir and recording identity is ambiguous. Never
            // adopt an existing directory (or allocate a second one) on a guess.
            if candidate.try_exists().unwrap_or(true) {
                return Err(directory_error(candidate));
            }
            candidate
                .parent()
                .ok_or_else(|| directory_error(candidate))?
                .to_owned()
        } else if let Some(root) = settings.independent_root {
            PathBuf::from(root)
        } else {
            let root = default_root().ok_or_else(|| directory_error(Path::new("Documents")))?;
            std::fs::create_dir_all(&root).map_err(|_| directory_error(&root))?;
            root
        };
        let canonical = normalize_directory(root.to_str().ok_or_else(|| directory_error(&root))?)
            .map_err(|_| directory_error(&root))?;
        if Path::new(&canonical) != root {
            return Err(directory_error(&root));
        }
        let title = directory_title(text);
        for n in 1..=9999 {
            let path = if let Some(candidate) = &reserved {
                PathBuf::from(candidate)
            } else if n == 1 {
                root.join(&title)
            } else {
                root.join(format!("{title} ({n})"))
            };
            let name = path.to_str().ok_or_else(|| directory_error(&path))?;
            if cfg!(windows) && name.encode_utf16().count() >= 248 {
                return Err(directory_error(&path));
            }
            if reserved.is_none() {
                if path.symlink_metadata().is_ok() {
                    continue;
                }
                let changed = self.conn.lock().execute(
                    "INSERT INTO independent_starts(submission_id, candidate, phase)
                     SELECT ?1, ?2, 'reserved' WHERE NOT EXISTS(SELECT 1 FROM directories WHERE path=?2 AND trashed=0)
                     ON CONFLICT(candidate) DO NOTHING", params![id, name])?;
                if changed == 0 {
                    continue;
                }
            }
            // Capture the identity before making the predictable final name
            // visible. Never grant trash eligibility to a later occupant.
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let allocation = {
                let leaf = path
                    .file_name()
                    .and_then(|part| part.to_str())
                    .ok_or_else(|| directory_error(&path))?;
                super::staging::Staging::create(&root)
                    .and_then(|stage| stage.publish(leaf))
                    .map(Some)
            };
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            let allocation = std::fs::create_dir(&path)
                .map(|_| None::<crate::core::directories::DirectoryIdentity>);
            let identity = match allocation {
                Ok(identity) => identity,
                Err(error) => {
                    if reserved.is_some() {
                        return Err(directory_error(&path));
                    }
                    self.conn.lock().execute(
                        "DELETE FROM independent_starts WHERE submission_id=?1 AND phase='reserved'",
                        [id],
                    )?;
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        continue;
                    }
                    return Err(directory_error(&path));
                }
            };
            let actual = directory_identity(&path)?;
            if identity.is_some_and(|expected| expected != actual)
                || normalize_directory(name)? != name
            {
                return Err(directory_error(&path));
            }
            let directory_id =
                self.register_allocation(id, name, DirectorySource::Relay, actual.record())?;
            return self.directory_location(directory_id);
        }
        Err(directory_error(&root))
    }

    fn register_allocation(
        &self,
        id: &str,
        path: &str,
        source: DirectorySource,
        identity: String,
    ) -> CoreResult<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        let directory_id =
            Self::insert_directory_in(&tx, path.to_owned(), source, Some(identity))?.id;
        if tx.execute(
            "UPDATE independent_starts SET phase='allocated',directory_id=?2,candidate=NULL
                       WHERE submission_id=?1 AND phase='reserved'
                       AND (?3 OR EXISTS (SELECT 1 FROM drafts
                         WHERE project_id IS NULL AND thread_id IS NULL AND json_extract(input_json,'$.submissionId')=?1))",
            params![id, directory_id, source == DirectorySource::Relay],
        )? != 1
        {
            return Err(CoreError::invalid_request("Directory reservation changed"));
        }
        tx.commit()?;
        Ok(directory_id)
    }

    pub(crate) fn transition_start(
        &self,
        id: &str,
        from: FirstDelivery,
        to: FirstDelivery,
    ) -> CoreResult<()> {
        let count = self.conn.lock().execute(
            "UPDATE independent_starts SET phase=?3 WHERE submission_id=?1 AND phase=?2",
            params![id, phase_name(from), phase_name(to)],
        )?;
        if count != 1 {
            return Err(CoreError::invalid_request("Submission changed"));
        }
        Ok(())
    }

    pub(crate) fn register_first_thread(&self, id: &str, session: &Session) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        Self::insert_session_in(&tx, session)?;
        if tx.execute(
            "UPDATE independent_starts SET phase='created',thread_id=?2
            WHERE submission_id=?1 AND phase='starting' AND directory_id=?3",
            params![id, session.thread_id, session.directory_id],
        )? != 1
        {
            return Err(CoreError::invalid_request("Submission changed"));
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn accept_first_turn(&self, id: &str, revision: i64) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if tx.execute(
            "UPDATE independent_starts SET phase='accepted' WHERE submission_id=?1 AND phase='uncertain'",
            [id],
        )? != 1 {
            return Err(CoreError::invalid_request("Submission changed"));
        }
        tx.execute(
            "DELETE FROM drafts WHERE revision=?1 AND project_id IS NULL AND thread_id IS NULL",
            [revision],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn relocate_directory(
        &self,
        target: &ConversationTarget,
        path: &str,
        submission_id: Option<&str>,
    ) -> CoreResult<()> {
        let path = normalize_directory(path)?;
        let requested = Path::new(&path);
        Self::check_working_path(&self.conn.lock(), requested)?;
        let draft_id = if *target == ConversationTarget::NewIndependent {
            Some(submission_id.ok_or_else(|| CoreError::invalid_request("Missing submission id"))?)
        } else {
            None
        };
        let Some(location) = self.resolve_target(target)? else {
            if let Some(id) = draft_id
                && self
                    .first_start(id)?
                    .is_some_and(|s| s.phase == FirstDelivery::Reserved)
            {
                self.register_allocation(
                    id,
                    &path,
                    DirectorySource::User,
                    directory_identity(requested)?.record(),
                )?;
                return Ok(());
            }
            return Err(CoreError::invalid_request("No allocated directory"));
        };
        let dir = location
            .directory
            .ok_or_else(|| CoreError::invalid_request("Not independent"))?;
        let identity = directory_identity(requested)?.record();
        // Relocation is a user selection. Never transfer trash eligibility.
        if self.conn.lock().execute(
            "UPDATE directories SET path=?1, identity=?2, source='user'
            WHERE id=?3 AND path=?4 AND trashed=0 AND (?5 IS NULL OR EXISTS (
                SELECT 1 FROM drafts JOIN independent_starts ON submission_id=json_extract(input_json,'$.submissionId')
                WHERE project_id IS NULL AND drafts.thread_id IS NULL AND submission_id=?5 AND directory_id=?3))",
            params![path, identity, dir.id, dir.path, draft_id],
        )? != 1
        {
            return Err(CoreError::invalid_request("Directory changed"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::SettingsUpdate;
    #[test]
    fn locating_a_reserved_draft_checks_the_submission_and_binds_the_selected_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("recovered");
        std::fs::create_dir(&path).unwrap();
        let selected = path.to_str().unwrap();
        let store = Store::open_in_memory().unwrap();
        let target = ConversationTarget::NewIndependent;
        let id = uuid::Uuid::new_v4().to_string();
        store.conn.lock().execute(
            "INSERT INTO independent_starts(submission_id,phase,candidate) VALUES(?1,'reserved',?2)",
            params![id, selected],
        ).unwrap();
        let draft = crate::core::model::DraftInput {
            submission_id: Some(id.clone()),
            text: "notes".into(),
            ..Default::default()
        };
        store.save_draft(&target, draft, 1).unwrap();
        assert!(
            store
                .relocate_directory(&target, selected, Some("stale"))
                .is_err()
        );
        store
            .relocate_directory(&target, selected, Some(&id))
            .unwrap();
        let location = store.resolve_target(&target).unwrap().unwrap();
        assert!(location.checked_cwd().is_ok());
        assert_eq!(
            location.directory.as_ref().unwrap().source,
            DirectorySource::User
        );
        std::fs::rename(&path, root.path().join("moved")).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(location.checked_cwd().is_err());
        assert!(
            store
                .relocate_directory(&target, selected, Some("stale"))
                .is_err()
        );
    }

    #[test]
    fn collision_and_reservation_recovery_never_adopt_unidentified_files() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("db");
        let store = Store::open(&db).unwrap();
        store
            .update_settings(&SettingsUpdate {
                independent_root: Some(root.path().to_str().unwrap().to_string()),
                ..Default::default()
            })
            .unwrap();
        let first = store
            .allocate_directory("a", "\n .:/?*CON... \n more")
            .unwrap();
        let second = store.allocate_directory("b", "CON").unwrap();
        assert!(first.cwd.ends_with(" CON"));
        assert_eq!(second.cwd, format!("{} (2)", first.cwd));
        assert!(directory_title("///???.").ends_with(" 新对话"));
        assert!(directory_title(&"🥚".repeat(100)).len() <= 171);
        let path = root.path().join("reserved");
        store.conn.lock().execute("INSERT INTO independent_starts(submission_id,phase,candidate) VALUES('c','reserved',?1)",[path.to_str().unwrap()]).unwrap();
        drop(store);
        std::fs::create_dir(&path).unwrap();
        let store = Store::open(&db).unwrap();
        assert!(store.allocate_directory("c", "retry").is_err());
        assert!(path.is_dir());
        assert_eq!(store.allocate_directory("a", "edited").unwrap(), first);
        assert!(!root.path().join(directory_title("retry")).exists());
    }
}
