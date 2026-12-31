use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::Store;
use super::home::{CatalogCheck, visit_other_catalogs};
use crate::core::directories::{
    contains, create_default_root, directory_error, directory_identity, directory_title,
    normalize_directory,
};
use crate::core::errors::{CoreError, CoreResult};
use crate::core::model::{
    ApprovalPreset, ConversationTarget, DirectorySource, Draft, DraftApproval, FirstDelivery,
    FirstRecovery, Session, SessionLocation, SubmissionId,
};

pub(crate) struct FirstStart {
    pub phase: FirstDelivery,
    pub directory_id: Option<i64>,
    pub thread_id: Option<String>,
    candidate: Option<String>,
    session_approval_preset: Option<ApprovalPreset>,
}

impl FirstStart {
    pub(crate) fn reservation_error(&self) -> CoreError {
        match &self.candidate {
            Some(path) => directory_error(Path::new(path)),
            None => CoreError::internal("Missing directory reservation"),
        }
    }

    pub(super) fn recovery(self) -> FirstRecovery {
        FirstRecovery {
            phase: self.phase,
            thread_id: self.thread_id,
            session_approval_preset: self.session_approval_preset,
            can_retry: self.phase.can_retry(),
        }
    }
}

// A root can contain many independent folders. A working folder must be
// disjoint in both directions, except for its own relocation or reservation.
#[derive(Clone, Copy)]
pub(super) enum Destination {
    Root,
    Allocation(SubmissionId),
    Existing(i64),
    Registration,
}

pub(super) fn configured_root(conn: &Connection) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM settings WHERE key='independent_root'",
        [],
        |row| row.get(0),
    )
    .optional()
}

fn overlap() -> CoreError {
    CoreError::new(
        crate::core::errors::codes::DIRECTORY_OVERLAP,
        "Independent working folders cannot overlap",
    )
}

fn claim_child(root: &Path, path: &Path, claimed: &mut HashSet<OsString>) {
    if let Ok(relative) = path.strip_prefix(root)
        && let Some(child) = relative.iter().next()
    {
        claimed.insert(child.to_owned());
    }
}

/// For roots, also return child names claimed by a catalog, even when a
/// folder has been moved or a reservation has not yet been published.
pub(super) fn check_isolation(
    conn: &Connection,
    path: &Path,
    destination: Destination,
) -> CoreResult<HashSet<OsString>> {
    // IDs and reservation exemptions only apply in the active catalog.
    // Sibling workspaces may use the same parent, even across homes.
    let ancestors = path
        .ancestors()
        .map(|parent| directory_identity(parent).map(|id| id.record()))
        .collect::<CoreResult<HashSet<_>>>()?;
    let mut claimed = HashSet::new();
    check_catalog(conn, path, destination, &ancestors, &mut claimed)?;
    let other_destination = match destination {
        Destination::Root => Destination::Root,
        _ => Destination::Registration,
    };
    visit_other_catalogs(conn, CatalogCheck::Workspace, |other| {
        // A root can contain workspaces from both homes. A workspace cannot
        // take over the other home's root, even before its first allocation.
        if let Some(root) = configured_root(other)? {
            let root = Path::new(&root);
            if matches!(destination, Destination::Root) {
                claim_child(path, root, &mut claimed);
            } else if root.starts_with(path)
                || (root.is_dir() && contains(path, &root.canonicalize()?)?)
            {
                return Err(overlap());
            }
        }
        check_catalog(other, path, other_destination, &ancestors, &mut claimed)
    })?;
    Ok(claimed)
}

fn check_catalog(
    conn: &Connection,
    path: &Path,
    destination: Destination,
    ancestors: &HashSet<String>,
    claimed: &mut HashSet<OsString>,
) -> CoreResult<()> {
    let own_directory = match destination {
        Destination::Existing(id) => Some(id),
        _ => None,
    };
    let own_reservation = match destination {
        Destination::Allocation(id) => Some(id.to_string()),
        _ => None,
    };
    let working = !matches!(destination, Destination::Root);
    // Compare the registered identity too. Moving a workspace while Relay is
    // closed can put it above the new path without leaving the old path intact.
    let mut stmt = conn.prepare(
        "SELECT path,identity FROM directories WHERE trashed=0 AND id IS NOT ?1
         UNION ALL SELECT candidate,NULL FROM independent_starts
             WHERE candidate IS NOT NULL AND submission_id IS NOT ?2",
    )?;
    let rows = stmt.query_map(params![own_directory, own_reservation], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    })?;
    for row in rows {
        let (other, registered) = row?;
        let other = Path::new(&other);
        if !working {
            claim_child(path, other, claimed);
        }
        if path.starts_with(other)
            || working && other.starts_with(path)
            || registered.is_some_and(|id| ancestors.contains(&id))
            || (other.is_dir() && {
                let resolved = other.canonicalize()?;
                ancestors.contains(&directory_identity(&resolved)?.record())
                    || working && contains(path, &resolved)?
            })
        {
            return Err(overlap());
        }
    }
    Ok(())
}

impl Store {
    pub(crate) fn first_start(&self, id: SubmissionId) -> CoreResult<Option<FirstStart>> {
        Self::first_start_in(&self.conn.lock(), id)
    }

    pub(super) fn first_start_in(
        conn: &Connection,
        id: SubmissionId,
    ) -> CoreResult<Option<FirstStart>> {
        Ok(conn.query_row(
            "SELECT json_quote(i.phase), i.directory_id, i.thread_id, i.candidate, s.approval_preset
             FROM independent_starts i LEFT JOIN sessions s ON s.thread_id=i.thread_id
             WHERE i.submission_id=?1",
            [id.to_string()],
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

    pub(crate) fn allocate_directory(
        &self,
        id: SubmissionId,
        text: &str,
    ) -> CoreResult<SessionLocation> {
        if let Some(previous) = self.first_start(id)? {
            if let Some(directory_id) = previous.directory_id {
                let location = self.directory_location(directory_id)?;
                let path = Path::new(location.checked_cwd()?);
                check_isolation(&self.conn.lock(), path, Destination::Existing(directory_id))?;
                return Ok(location);
            }
            // A saved reservation may already have been published and then
            // moved. Even a missing candidate requires explicit relocation.
            return Err(previous.reservation_error());
        }
        let root = if let Some(root) = self.get_settings()?.independent_root {
            PathBuf::from(root)
        } else {
            create_default_root()?
        };
        let canonical = normalize_directory(root.to_str().ok_or_else(|| directory_error(&root))?)
            .map_err(|_| directory_error(&root))?;
        if Path::new(&canonical) != root {
            return Err(directory_error(&root));
        }
        let claimed = check_isolation(&self.conn.lock(), &root, Destination::Root)?;
        let title = directory_title(text);
        for n in 1..=9999 {
            let path = if n == 1 {
                root.join(&title)
            } else {
                root.join(format!("{title} ({n})"))
            };
            let name = path.to_str().ok_or_else(|| directory_error(&path))?;
            if cfg!(windows) && name.encode_utf16().count() >= 248 {
                return Err(directory_error(&path));
            }
            if path
                .file_name()
                .is_some_and(|child| claimed.contains(child))
                || path.symlink_metadata().is_ok()
            {
                continue;
            }
            let changed = self.conn.lock().execute(
                "INSERT INTO independent_starts(submission_id, candidate, phase)
                 SELECT ?1, ?2, 'reserved' WHERE NOT EXISTS(SELECT 1 FROM directories WHERE path=?2 AND trashed=0)
                 ON CONFLICT(candidate) DO NOTHING", params![id.to_string(), name])?;
            if changed == 0 {
                continue;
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
                    self.conn.lock().execute(
                        "DELETE FROM independent_starts WHERE submission_id=?1 AND phase='reserved'",
                        [id.to_string()],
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
        id: SubmissionId,
        path: &str,
        source: DirectorySource,
        identity: String,
    ) -> CoreResult<i64> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let requested = Path::new(path);
        if source == DirectorySource::User {
            Self::check_working_path(&tx, requested)?;
        }
        check_isolation(&tx, requested, Destination::Allocation(id))?;
        if normalize_directory(path)? != path || directory_identity(requested)?.record() != identity
        {
            return Err(directory_error(requested));
        }
        let directory_id =
            Self::insert_directory_in(&tx, path.to_owned(), source, Some(identity))?.id;
        if tx.execute(
            "UPDATE independent_starts SET phase='allocated',directory_id=?2,candidate=NULL
                       WHERE submission_id=?1 AND phase='reserved'
                       AND (?3 OR EXISTS (SELECT 1 FROM drafts
                         WHERE project_id IS NULL AND thread_id IS NULL AND json_extract(input_json,'$.submissionId')=?1))",
            params![id.to_string(), directory_id, source == DirectorySource::Relay],
        )? != 1
        {
            return Err(CoreError::invalid_request("Directory reservation changed"));
        }
        tx.commit()?;
        Ok(directory_id)
    }

    pub(crate) fn transition_start(
        &self,
        id: SubmissionId,
        from: FirstDelivery,
        to: FirstDelivery,
    ) -> CoreResult<()> {
        let count = self.conn.lock().execute(
            "UPDATE independent_starts SET phase=json_extract(?3,'$')
             WHERE submission_id=?1 AND phase=json_extract(?2,'$')",
            params![
                id.to_string(),
                serde_json::to_string(&from)?,
                serde_json::to_string(&to)?
            ],
        )?;
        if count != 1 {
            return Err(CoreError::invalid_request("Submission changed"));
        }
        Ok(())
    }

    // Commit the one-shot selection with the session edit. The editor revision
    // still identifies the original submission for a later acknowledgement.
    pub(super) fn consume_approval(
        tx: &rusqlite::Transaction<'_>,
        draft: &Draft,
    ) -> CoreResult<()> {
        if draft.input.options.approval_preset.is_some() {
            let id = draft.input.required_submission_id()?.to_string();
            for table in ["drafts", "held_drafts"] {
                tx.execute(
                    &format!("UPDATE {table} SET input_json=json_set(input_json, '$.options.approvalPreset', NULL)
                     WHERE revision=?1 AND project_id IS NULL AND thread_id IS NULL
                       AND json_extract(input_json,'$.submissionId')=?2"),
                    params![draft.revision, id],
                )?;
            }
        }
        Ok(())
    }

    // An empty Codex thread may have no persisted rollout after restart.
    // Release only that local placeholder, never its folder or Codex history.
    pub(crate) fn release_unpersisted_thread(
        &self,
        session: &Session,
        draft: &mut Draft,
    ) -> CoreResult<()> {
        let id = draft.input.required_submission_id()?;
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        // Pin the inherited policy before detaching, including across a crash
        // or failed thread/start between this transaction and registration.
        draft
            .input
            .options
            .approval_preset
            .get_or_insert(DraftApproval::Preset(session.options.approval_preset));
        let released = tx.execute(
            "UPDATE independent_starts SET phase='allocated', thread_id=NULL
             WHERE submission_id=?1 AND phase='created' AND thread_id=?2 AND directory_id=?3",
            params![id.to_string(), session.thread_id, session.directory_id],
        )?;
        let saved = tx.execute(
            "UPDATE drafts SET input_json=?1 WHERE revision=?2 AND project_id IS NULL AND thread_id IS NULL
             AND json_extract(input_json,'$.submissionId')=?3",
            params![serde_json::to_string(&draft.input)?, draft.revision, id.to_string()],
        )?;
        let removed = tx.execute(
            "DELETE FROM sessions WHERE thread_id=?1 AND directory_id=?2 AND archived_at IS NULL
             AND last_sent_at IS NULL AND forked_from IS NULL
             AND NOT EXISTS(SELECT 1 FROM drafts WHERE thread_id=?1)
             AND NOT EXISTS(SELECT 1 FROM held_drafts WHERE thread_id=?1)
             AND NOT EXISTS(SELECT 1 FROM queue_items WHERE thread_id=?1)
             AND NOT EXISTS(SELECT 1 FROM sessions WHERE forked_from=?1)",
            params![session.thread_id, session.directory_id],
        )?;
        if (released, saved, removed) != (1, 1, 1) {
            return Err(CoreError::invalid_request(
                "Cannot replace a changed first submission",
            ));
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn register_first_thread(&self, session: &Session, draft: &Draft) -> CoreResult<()> {
        let id = draft.input.required_submission_id()?;
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        Self::insert_session_in(&tx, session)?;
        Self::consume_approval(&tx, draft)?;
        if tx.execute(
            "UPDATE independent_starts SET phase='created',thread_id=?2
            WHERE submission_id=?1 AND phase='starting' AND directory_id=?3",
            params![id.to_string(), session.thread_id, session.directory_id],
        )? != 1
        {
            return Err(CoreError::invalid_request("Submission changed"));
        }
        tx.commit()?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn accept_first_turn(&self, id: SubmissionId, revision: i64) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        if tx.execute(
            "UPDATE independent_starts SET phase='accepted' WHERE submission_id=?1 AND phase='uncertain'",
            [id.to_string()],
        )? != 1 {
            return Err(CoreError::invalid_request("Submission changed"));
        }
        tx.execute(
            "UPDATE sessions SET last_sent_at=?1 WHERE thread_id=(SELECT thread_id FROM independent_starts WHERE submission_id=?2)",
            params![super::now_ms(), id.to_string()],
        )?;
        Self::consume_revision(&tx, revision)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn relocate_directory(
        &self,
        target: &ConversationTarget,
        path: &str,
        submission_id: Option<SubmissionId>,
    ) -> CoreResult<()> {
        let path = normalize_directory(path)?;
        let requested = Path::new(&path);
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
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::check_working_path(&tx, requested)?;
        check_isolation(&tx, requested, Destination::Existing(dir.id))?;
        let identity = directory_identity(requested)?.record();
        // Relocation is a user selection. Never transfer trash eligibility.
        if tx.execute(
            "UPDATE directories SET path=?1, identity=?2, source='user'
            WHERE id=?3 AND path=?4 AND trashed=0 AND (?5 IS NULL OR EXISTS (
                SELECT 1 FROM drafts JOIN independent_starts ON submission_id=json_extract(input_json,'$.submissionId')
                WHERE project_id IS NULL AND drafts.thread_id IS NULL AND submission_id=?5 AND directory_id=?3))",
            params![path, identity, dir.id, dir.path, draft_id.map(|id| id.to_string())],
        )? != 1
        {
            return Err(CoreError::invalid_request("Directory changed"));
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::SettingsUpdate;

    #[test]
    fn every_delivery_phase_round_trips_through_the_schema() {
        use FirstDelivery::*;
        let store = Store::open_in_memory().unwrap();
        let root = tempfile::tempdir().unwrap();
        let directory = store
            .register_directory(root.path().to_str().unwrap(), DirectorySource::User)
            .unwrap();
        for phase in [Reserved, Allocated, Starting, Created, Uncertain, Accepted] {
            let id = SubmissionId::new_v4();
            let value = serde_json::to_string(&phase).unwrap();
            store.conn.lock().execute(
                "INSERT INTO independent_starts (submission_id,phase,candidate,directory_id,thread_id)
                 VALUES (?1,json_extract(?2,'$'),?3,?4,?5)",
                params![id.to_string(), value, (phase == Reserved).then_some("candidate"),
                    (phase != Reserved).then_some(directory.id),
                    matches!(phase, Created | Uncertain | Accepted).then_some("thread")],
            ).unwrap();
            store.transition_start(id, phase, phase).unwrap();
            assert_eq!(store.first_start(id).unwrap().unwrap().phase, phase);
            store
                .conn
                .lock()
                .execute(
                    "DELETE FROM independent_starts WHERE submission_id=?1",
                    [id.to_string()],
                )
                .unwrap();
        }
    }

    #[test]
    fn locating_a_reserved_draft_checks_the_submission_and_binds_the_selected_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("recovered");
        std::fs::create_dir(&path).unwrap();
        let selected = path.to_str().unwrap();
        let store = Store::open_in_memory().unwrap();
        let target = ConversationTarget::NewIndependent;
        let id = SubmissionId::new_v4();
        store.conn.lock().execute(
            "INSERT INTO independent_starts(submission_id,phase,candidate) VALUES(?1,'reserved',?2)",
            params![id.to_string(), selected],
        ).unwrap();
        let draft = crate::core::model::DraftInput {
            submission_id: Some(id),
            text: "notes".into(),
            ..Default::default()
        };
        store.save_draft(&target, draft, 1).unwrap();
        assert!(
            store
                .relocate_directory(&target, selected, Some(SubmissionId::new_v4()))
                .is_err()
        );
        store
            .relocate_directory(&target, selected, Some(id))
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
                .relocate_directory(&target, selected, Some(SubmissionId::new_v4()))
                .is_err()
        );
    }

    #[test]
    fn moved_reservation_needs_confirmation_even_when_the_candidate_is_missing() {
        use crate::core::model::DraftInput;
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("db");
        let target = ConversationTarget::NewIndependent;
        let id = SubmissionId::new_v4();
        let candidate = root.path().join("candidate");
        let moved = root.path().join("moved");
        let store = Store::open(&db).unwrap();
        let input = DraftInput {
            submission_id: Some(id),
            text: "original".into(),
            ..Default::default()
        };
        store.save_draft(&target, input, 1).unwrap();
        store.conn.lock().execute(
            "INSERT INTO independent_starts(submission_id,phase,candidate) VALUES(?1,'reserved',?2)",
            params![id.to_string(), candidate.to_str().unwrap()]).unwrap();
        std::fs::create_dir(&candidate).unwrap();
        std::fs::write(candidate.join("notes"), "keep").unwrap();
        drop(store);
        std::fs::rename(&candidate, &moved).unwrap();

        let store = Store::open(&db).unwrap();
        let saved = store.get_draft(&target).unwrap().unwrap();
        assert!(!saved.recovery.as_ref().unwrap().can_retry);
        assert!(store.allocate_directory(id, "retry").is_err());
        assert!(!candidate.exists());
        assert_eq!(store.get_draft(&target).unwrap(), Some(saved));
        store
            .relocate_directory(&target, moved.to_str().unwrap(), Some(id))
            .unwrap();
        let location = store.allocate_directory(id, "retry").unwrap();
        assert_eq!(
            location.cwd,
            normalize_directory(moved.to_str().unwrap()).unwrap()
        );
        assert_eq!(location.directory.unwrap().source, DirectorySource::User);
        assert_eq!(
            std::fs::read_to_string(moved.join("notes")).unwrap(),
            "keep"
        );
        assert!(!candidate.exists());
    }

    #[test]
    fn pr35_shared_root_does_not_reuse_a_missing_workspace_in_another_home() {
        use crate::store::home::Selection;
        let data = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let open = |dir: &Path| {
            let store = Store::open_desktop(data.path(), Selection::Choose(dir.into())).unwrap();
            store
                .update_settings(&SettingsUpdate {
                    independent_root: Some(work.path().to_str().unwrap().into()),
                    ..Default::default()
                })
                .unwrap();
            store
        };
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = open(a.path())
            .allocate_directory(SubmissionId::new_v4(), "notes")
            .unwrap();
        std::fs::rename(&first.cwd, work.path().join("moved")).unwrap();
        let second = open(b.path())
            .allocate_directory(SubmissionId::new_v4(), "notes")
            .unwrap();
        assert_ne!(first.cwd, second.cwd);
        assert!(!Path::new(&first.cwd).exists());
    }

    #[test]
    fn independent_folders_remain_disjoint_after_root_changes_moves_and_relocation() {
        use crate::core::errors::codes;
        use crate::core::model::DraftInput;
        let root = tempfile::tempdir().unwrap();
        let first_root = root.path().join("first");
        let second_root = root.path().join("second");
        std::fs::create_dir(&first_root).unwrap();
        std::fs::create_dir(&second_root).unwrap();
        let store = Store::open_in_memory().unwrap();
        let set_root = |path: &Path| {
            store.update_settings(&SettingsUpdate {
                independent_root: Some(path.to_str().unwrap().into()),
                ..Default::default()
            })
        };
        let settings = set_root(&first_root).unwrap();
        let a = store
            .allocate_directory(SubmissionId::new_v4(), "a")
            .unwrap();
        let folder = Path::new(&a.cwd);
        let child = folder.join("inside");
        std::fs::create_dir(&child).unwrap();
        for invalid in [folder, &child] {
            assert_eq!(
                set_root(invalid).unwrap_err().code,
                codes::DIRECTORY_OVERLAP
            );
            assert_eq!(store.get_settings().unwrap(), settings);
        }
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(&child, &alias).unwrap();
            assert_eq!(set_root(&alias).unwrap_err().code, codes::DIRECTORY_OVERLAP);
        }

        set_root(&second_root).unwrap();
        // The root was safe at selection, but was replaced by the first
        // workspace before another conversation was started.
        let original = root.path().join("original");
        std::fs::rename(&second_root, &original).unwrap();
        std::fs::rename(folder, &second_root).unwrap();
        let b = SubmissionId::new_v4();
        assert_eq!(
            store.allocate_directory(b, "b").unwrap_err().code,
            codes::DIRECTORY_OVERLAP
        );
        assert!(store.first_start(b).unwrap().is_none());
        assert_eq!(std::fs::read_dir(&second_root).unwrap().count(), 1);
        std::fs::rename(&second_root, folder).unwrap();
        std::fs::rename(&original, &second_root).unwrap();

        let target = ConversationTarget::NewIndependent;
        store
            .save_draft(
                &target,
                DraftInput {
                    submission_id: Some(b),
                    text: "b".into(),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        let location = store.allocate_directory(b, "b").unwrap();
        for invalid in [folder, &child, &first_root] {
            assert_eq!(
                store
                    .relocate_directory(&target, invalid.to_str().unwrap(), Some(b))
                    .unwrap_err()
                    .code,
                codes::DIRECTORY_OVERLAP
            );
            assert_eq!(
                store.resolve_target(&target).unwrap().as_ref(),
                Some(&location)
            );
        }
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
        let a = SubmissionId::new_v4();
        let first = store
            .allocate_directory(a, "\n .:/?*CON... \n more")
            .unwrap();
        let second = store
            .allocate_directory(SubmissionId::new_v4(), "CON")
            .unwrap();
        assert!(first.cwd.ends_with(" CON"));
        assert_eq!(second.cwd, format!("{} (2)", first.cwd));
        assert!(directory_title("///???.").ends_with(" 新对话"));
        assert!(directory_title(&"🥚".repeat(100)).len() <= 171);
        let c = SubmissionId::new_v4();
        let path = root.path().join("reserved");
        store.conn.lock().execute("INSERT INTO independent_starts(submission_id,phase,candidate) VALUES(?1,'reserved',?2)",params![c.to_string(),path.to_str().unwrap()]).unwrap();
        drop(store);
        std::fs::create_dir(&path).unwrap();
        let store = Store::open(&db).unwrap();
        assert!(store.allocate_directory(c, "retry").is_err());
        assert!(path.is_dir());
        assert_eq!(store.allocate_directory(a, "edited").unwrap(), first);
        assert!(!root.path().join(directory_title("retry")).exists());
    }
}
