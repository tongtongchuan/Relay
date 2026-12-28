//! Only Relay allocations with a verifiable identity are eligible. The UI
//! probe is advisory. The final check runs under a SQLite write transaction.
use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior, params};

use super::Store;
use crate::core::directories::{
    DirectoryIdentity, contains, directory_identity, normalize_directory,
};
use crate::core::errors::{CoreError, CoreResult};

trait Trash {
    fn available(&self, path: &Path) -> bool;
    fn put(&self, path: &Path, identity: &DirectoryIdentity) -> CoreResult<()>;
}

struct SystemTrash;

// Shell operations which might permanently delete when recycling is unavailable
// cannot satisfy this contract.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl Trash for SystemTrash {
    fn available(&self, _: &Path) -> bool {
        false
    }
    fn put(&self, _: &Path, _: &DirectoryIdentity) -> CoreResult<()> {
        Err(unsafe_path())
    }
}

fn unsafe_path() -> CoreError {
    CoreError::invalid_request("Cannot safely move this directory to the trash")
}

fn checked_directory(
    conn: &Connection,
    id: i64,
    owner: &str,
    trash: &impl Trash,
) -> CoreResult<(PathBuf, DirectoryIdentity)> {
    if super::forks::must_keep_files(conn, id)? {
        return Err(unsafe_path());
    }
    let (path, registered): (String, String) = conn.query_row(
        "SELECT path,identity FROM directories WHERE id=?1 AND trashed=0 AND source='relay' AND identity IS NOT NULL
         AND EXISTS (SELECT 1 FROM independent_starts WHERE directory_id=?1 AND phase='accepted')
         AND NOT EXISTS(SELECT 1 FROM sessions WHERE directory_id=?1 AND thread_id<>?2)",
        params![id, owner],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let target = PathBuf::from(&path);
    let identity = directory_identity(&target)?;
    if target.parent().and_then(Path::parent).is_none()
        || !identity.verifies(&registered)
        || normalize_directory(&path)? != path
        || !trash.available(&target)
    {
        return Err(unsafe_path());
    }
    Store::check_working_path(conn, &target)?;
    check_overlaps(conn, &target, Some(id))?;
    super::home::check_other_catalogs(conn, &target)?;
    Ok((target, identity))
}

pub(super) fn check_overlaps(
    conn: &Connection,
    target: &Path,
    skip: Option<i64>,
) -> CoreResult<()> {
    // The current root was checked by Store::check_working_path. Another
    // home's root may be shared, but must never be inside the trash target.
    if skip.is_none()
        && let Some(root) = super::independent::configured_root(conn)?
        && (normalize_directory(&root)? != root || contains(target, Path::new(&root))?)
    {
        return Err(unsafe_path());
    }
    // An accepted receipt with no remaining session only records history.
    // Keep checking existing folders and any possible overlap. Only a missing,
    // unrelated historical path may be ignored. Unknown ownership fails closed.
    let mut paths = conn.prepare(
        "SELECT path, 0 FROM project_folders
         UNION ALL SELECT candidate, 0 FROM independent_starts WHERE candidate IS NOT NULL
         UNION ALL SELECT d.path,
             EXISTS(SELECT 1 FROM independent_starts i WHERE i.directory_id=d.id AND i.phase='accepted')
             AND NOT EXISTS(SELECT 1 FROM sessions s WHERE s.directory_id=d.id)
           FROM directories d WHERE d.id IS NOT ?1 AND d.trashed=0"
    )?;
    for row in paths.query_map([skip], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
    })? {
        let (other, historical) = row?;
        let path = Path::new(&other);
        if historical
            && !target.starts_with(path)
            && !path.starts_with(target)
            && path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        if normalize_directory(&other)? != other
            || contains(path, target)?
            || contains(target, path)?
        {
            return Err(unsafe_path());
        }
    }
    Ok(())
}

impl Store {
    pub(crate) fn trash_candidate(&self, thread: &str) -> CoreResult<Option<String>> {
        let session = self.visible_session(thread)?;
        Ok(session
            .directory_id
            .filter(|_| !session.missing)
            .and_then(|id| checked_directory(&self.conn.lock(), id, thread, &SystemTrash).ok())
            .and_then(|(path, _)| path.to_str().map(str::to_owned)))
    }

    pub(crate) fn trash_unreferenced(&self, id: i64, expected: &str) -> CoreResult<()> {
        self.move_to_trash(id, expected, &SystemTrash)
    }

    fn move_to_trash(&self, id: i64, expected: &str, trash: &impl Trash) -> CoreResult<()> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (path, identity) = checked_directory(&tx, id, "", trash)?;
        if path != Path::new(expected) {
            return Err(unsafe_path());
        }
        trash.put(&path, &identity)?;
        // Retain the receipt, but release the old path for future allocations.
        tx.execute("UPDATE directories SET trashed=1 WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    use super::*;
    use crate::store::staging::Staging;
    use rustix::fs::{Access, AtFlags, RenameFlags, accessat, renameat_with};

    // Freedesktop home trash only. Require the desktop's private, existing
    // layout and a same-filesystem atomic move. Never copy or unlink files.
    fn open_trash(path: &Path) -> CoreResult<(File, File)> {
        let root = dirs::data_dir().ok_or_else(unsafe_path)?.join("Trash");
        open_layout(path, &root)
    }

    fn open_layout(path: &Path, root: &Path) -> CoreResult<(File, File)> {
        if root.canonicalize()? != root || path.starts_with(root) || root.starts_with(path) {
            return Err(unsafe_path());
        }
        let dev = path.symlink_metadata()?.dev();
        let private = |p: &Path| -> CoreResult<File> {
            if p.canonicalize()? != p {
                return Err(unsafe_path());
            }
            let file = File::open(p)?;
            let meta = file.metadata()?;
            if !meta.is_dir()
                || meta.uid() != rustix::process::geteuid().as_raw()
                || meta.mode() & 0o777 != 0o700
                || meta.dev() != dev
                || accessat(
                    &file,
                    ".",
                    Access::WRITE_OK | Access::EXEC_OK,
                    AtFlags::EACCESS,
                )
                .is_err()
            {
                return Err(unsafe_path());
            }
            Ok(file)
        };
        private(root)?;
        Ok((private(&root.join("files"))?, private(&root.join("info"))?))
    }

    fn fd_path(dir: &File, name: &str) -> PathBuf {
        use std::os::fd::AsRawFd;
        PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name)
    }

    impl Trash for SystemTrash {
        fn available(&self, path: &Path) -> bool {
            open_trash(path).is_ok()
                && Path::new("/proc/self/fd").is_dir()
                && path.parent().is_some_and(|dir| {
                    rustix::fs::access(dir, Access::WRITE_OK | Access::EXEC_OK).is_ok()
                })
        }

        fn put(&self, path: &Path, identity: &DirectoryIdentity) -> CoreResult<()> {
            put_in(path, identity, open_trash(path)?)
        }
    }

    fn put_in(
        path: &Path,
        identity: &DirectoryIdentity,
        (files, info): (File, File),
    ) -> CoreResult<()> {
        let stage = Staging::create(path.parent().ok_or_else(unsafe_path)?)?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(unsafe_path)?;
        let unique = format!("{name}-{}", uuid::Uuid::new_v4());
        let record = fd_path(&info, &format!("{unique}.trashinfo"));
        let mut metadata = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&record)?;
        let encoded: String = path
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .map(|byte| {
                if byte.is_ascii_alphanumeric() || b"-_./~".contains(byte) {
                    char::from(*byte).to_string()
                } else {
                    format!("%{byte:02X}")
                }
            })
            .collect();
        writeln!(
            metadata,
            "[Trash Info]\nPath={encoded}\nDeletionDate={}",
            chrono::Local::now().format("%Y-%m-%dT%H:%M:%S")
        )?;
        metadata.sync_all()?;
        let result = claim(&stage, path, name, identity, |claimed| {
            if directory_identity(claimed)? != *identity {
                return Err(unsafe_path());
            }
            renameat_with(&stage.dir, "work", &files, &unique, RenameFlags::NOREPLACE)
                .map_err(std::io::Error::from)?;
            Ok(())
        });
        if result.is_err() {
            // Only the .trashinfo record we created, never work files.
            let _ = std::fs::remove_file(record);
        }
        result
    }

    // renameat2 cannot test an inode conditionally. Claim the entry outside
    // the trash, then verify what was actually moved before recycling it.
    fn claim(
        stage: &Staging,
        path: &Path,
        name: &str,
        identity: &DirectoryIdentity,
        recycle: impl FnOnce(&Path) -> CoreResult<()>,
    ) -> CoreResult<()> {
        let source = fd_path(&stage.parent, name);
        if source.canonicalize()? != path || directory_identity(&source)? != *identity {
            return Err(unsafe_path());
        }
        renameat_with(
            &stage.parent,
            name,
            &stage.dir,
            "work",
            RenameFlags::NOREPLACE,
        )
        .map_err(std::io::Error::from)?;
        let claimed = fd_path(&stage.dir, "work");
        if let Err(err) = recycle(&claimed) {
            if renameat_with(
                &stage.dir,
                "work",
                &stage.parent,
                name,
                RenameFlags::NOREPLACE,
            )
            .is_err()
            {
                // Another entry took the original name. Keep both and tell
                // the user exactly where the staged data remains.
                let retained = std::fs::read_link(fd_path(&stage.dir, ""))
                    .unwrap_or_else(|_| stage.path.clone());
                return Err(unsafe_path().with_detail(retained.join("work").display().to_string()));
            }
            return Err(err);
        }
        Ok(())
    }

    #[test]
    fn failed_claim_never_overwrites_a_reoccupied_path_or_trashes_a_substitute() {
        use std::fs;
        let root = tempfile::tempdir().unwrap();
        let stage = Staging::create(root.path()).unwrap();
        let path = root.path().join("notes");
        fs::create_dir(&path).unwrap();
        let identity = directory_identity(&path).unwrap();
        let error = claim(&stage, &path, "notes", &identity, |claimed| {
            fs::rename(claimed, root.path().join("original"))?;
            fs::create_dir(claimed)?;
            fs::write(claimed.join("other"), "preserve")?;
            fs::create_dir(&path)?;
            Err(unsafe_path())
        })
        .unwrap_err();
        drop(stage);
        assert!(path.is_dir());
        assert_eq!(
            fs::read_to_string(Path::new(&error.detail.unwrap()).join("other")).unwrap(),
            "preserve"
        );
        assert_eq!(
            directory_identity(&root.path().join("original")).unwrap(),
            identity
        );
    }

    #[test]
    fn read_only_trash_is_unavailable() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let trash = root.path().join("trash");
        for path in [trash.clone(), trash.join("files"), trash.join("info")] {
            std::fs::create_dir(&path).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let notes = root.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        assert!(open_layout(&notes, &trash).is_ok());
        std::fs::set_permissions(trash.join("files"), std::fs::Permissions::from_mode(0o500))
            .unwrap();
        assert!(open_layout(&notes, &trash).is_err());
    }

    #[test]
    fn private_test_trash_uses_restorable_metadata_and_rechecks_the_source() {
        let root = tempfile::tempdir().unwrap();
        let files = root.path().join("files");
        let info = root.path().join("info");
        let folder = root.path().join("my notes");
        for dir in [&files, &info, &folder] {
            std::fs::create_dir(dir).unwrap();
        }
        let handles = || (File::open(&files).unwrap(), File::open(&info).unwrap());
        let identity = directory_identity(&folder).unwrap();
        assert!(put_in(&folder, &directory_identity(&files).unwrap(), handles()).is_err());
        assert!(folder.is_dir());
        assert_eq!(info.read_dir().unwrap().count(), 0);
        put_in(&folder, &identity, handles()).unwrap();
        let moved = files.read_dir().unwrap().next().unwrap().unwrap();
        assert_eq!(directory_identity(&moved.path()).unwrap(), identity);
        let record = info.join(format!("{}.trashinfo", moved.file_name().to_str().unwrap()));
        assert!(
            std::fs::read_to_string(record)
                .unwrap()
                .contains("/my%20notes\nDeletionDate=")
        );
    }
}

#[cfg(target_os = "macos")]
impl Trash for SystemTrash {
    fn available(&self, path: &Path) -> bool {
        use objc2_foundation::{
            NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
        };
        let Some(path) = path.to_str() else {
            return false;
        };
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
        url.fileReferenceURL().is_some()
            && NSFileManager::defaultManager()
                .URLForDirectory_inDomain_appropriateForURL_create_error(
                    NSSearchPathDirectory::TrashDirectory,
                    NSSearchPathDomainMask::UserDomainMask,
                    Some(&url),
                    false,
                )
                .is_ok()
    }

    fn put(&self, path: &Path, identity: &DirectoryIdentity) -> CoreResult<()> {
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        // A file-reference URL follows the object, not a subsequent occupant
        // of the same pathname. Refuse a moved object before calling Finder.
        let name = path.to_str().ok_or_else(unsafe_path)?;
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(name), true);
        let reference = url.fileReferenceURL().ok_or_else(unsafe_path)?;
        let resolve = || {
            reference
                .filePathURL()
                .and_then(|url| url.path())
                .map(|s| s.to_string())
        };
        if resolve().as_deref() != Some(name)
            || normalize_directory(name)? != name
            || directory_identity(path)? != *identity
            || resolve().as_deref() != Some(name)
        {
            return Err(unsafe_path());
        }
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&reference, None)
            .map_err(|_| unsafe_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{
        DirectorySource, FirstDelivery, Session, SessionLocation, SettingsUpdate, ThreadOptions,
    };
    use std::fs;

    struct Bin {
        destination: PathBuf,
        available: bool,
        fail: bool,
    }
    impl Trash for Bin {
        fn available(&self, _: &Path) -> bool {
            self.available
        }
        fn put(&self, path: &Path, identity: &DirectoryIdentity) -> CoreResult<()> {
            assert!(self.available);
            assert_eq!(directory_identity(path)?, *identity);
            if self.fail {
                return Err(CoreError::internal("simulated trash failure"));
            }
            fs::rename(path, &self.destination)?;
            Ok(())
        }
    }

    fn setup(root: &Path) -> (Store, SessionLocation, Bin) {
        let store = Store::open_in_memory().unwrap();
        store
            .update_settings(&SettingsUpdate {
                independent_root: Some(root.to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        let location = accepted(&store, uuid::Uuid::nil(), "first");
        fs::write(Path::new(&location.cwd).join("important.txt"), "keep").unwrap();
        (
            store,
            location,
            Bin {
                destination: root.join("test trash"),
                available: true,
                fail: false,
            },
        )
    }

    fn accepted(store: &Store, id: uuid::Uuid, thread: &str) -> SessionLocation {
        let location = store.allocate_directory(id, "CON").unwrap();
        let session = Session::new(thread.into(), &location, ThreadOptions::default(), 1);
        store
            .transition_start(id, FirstDelivery::Allocated, FirstDelivery::Starting)
            .unwrap();
        let draft = store
            .save_draft(
                &crate::core::model::ConversationTarget::NewIndependent,
                crate::core::model::DraftInput {
                    submission_id: Some(id),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        store.register_first_thread(&session, &draft).unwrap();
        store
            .transition_start(id, FirstDelivery::Created, FirstDelivery::Uncertain)
            .unwrap();
        store.accept_first_turn(id, draft.revision).unwrap();
        location
    }

    #[test]
    fn moved_retained_folder_does_not_block_an_unrelated_conversation() {
        let root = tempfile::tempdir().unwrap();
        let (store, a, bin) = setup(root.path());
        let b = accepted(&store, uuid::Uuid::new_v4(), "second");
        let id = b.directory_id().unwrap();
        let eligible = || checked_directory(&store.conn.lock(), id, "second", &bin);
        assert_eq!(eligible().unwrap().0, Path::new(&b.cwd));
        let moved = root.path().join("moved");
        fs::rename(&a.cwd, &moved).unwrap();
        assert!(
            eligible().is_err(),
            "a missing live reference must still block trash"
        );
        fs::rename(&moved, &a.cwd).unwrap();
        store.delete_session("first").unwrap();
        fs::rename(&a.cwd, &moved).unwrap();
        assert_eq!(eligible().unwrap().0, Path::new(&b.cwd));
        assert_eq!(
            store.first_start(uuid::Uuid::nil()).unwrap().unwrap().phase,
            FirstDelivery::Accepted
        );
        store.delete_session("second").unwrap();
        store.move_to_trash(id, &b.cwd, &bin).unwrap();
        assert!(bin.destination.is_dir());
        assert_eq!(
            fs::read_to_string(moved.join("important.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn missing_pending_or_unclassified_directories_still_prevent_recycling() {
        for pending in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let (store, a, bin) = setup(root.path());
            let path = if pending {
                store
                    .allocate_directory(uuid::Uuid::new_v4(), "unfinished")
                    .unwrap()
                    .cwd
            } else {
                let path = root.path().join("unclassified");
                fs::create_dir(&path).unwrap();
                store
                    .register_directory(path.to_str().unwrap(), DirectorySource::User)
                    .unwrap()
                    .path
            };
            fs::rename(path, root.path().join("moved")).unwrap();
            assert!(
                checked_directory(&store.conn.lock(), a.directory_id().unwrap(), "first", &bin)
                    .is_err()
            );
        }
    }

    #[test]
    fn an_unconfirmed_fork_protects_files_even_after_a_later_success() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("test.sqlite");
        let store = Store::open(&path).unwrap();
        let work = root.path().join("work");
        fs::create_dir(&work).unwrap();
        store
            .update_settings(&SettingsUpdate {
                independent_root: Some(work.to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        let location = accepted(&store, uuid::Uuid::nil(), "first");
        let bin = Bin {
            destination: root.path().join("trash"),
            available: true,
            fail: false,
        };
        let id = location.directory_id().unwrap();
        let first = store.visible_session("first").unwrap();
        let allowed = || checked_directory(&store.conn.lock(), id, "first", &bin).is_ok();
        let rejected = store.protect_fork(&first).unwrap();
        assert!(!allowed());
        store.fork_rejected(rejected).unwrap();
        assert!(allowed());

        let mut fork = Session::new("fork".into(), &location, ThreadOptions::default(), 2);
        fork.forked_from = Some("first".into());
        let register = || {
            let guard = store.protect_fork(&first).unwrap();
            store.insert_fork(&fork, None, guard).unwrap();
            store.delete_session("fork").unwrap();
        };
        register();
        assert!(allowed());
        let _lost = store.protect_fork(&first).unwrap();
        register();
        assert!(!allowed());
        drop(store);
        let store = Store::open(&path).unwrap();
        store.delete_session("first").unwrap();
        assert!(store.move_to_trash(id, &location.cwd, &bin).is_err());
        assert!(!bin.destination.exists());
    }

    #[test]
    fn trash_is_opt_in_rechecked_after_confirmation_and_never_falls_back() {
        let root = tempfile::tempdir().unwrap();
        let (store, location, mut bin) = setup(root.path());
        let id = location.directory_id().unwrap();
        let path = &location.cwd;
        assert!(checked_directory(&store.conn.lock(), id, "first", &bin).is_ok());
        let mut fork = Session::new("fork".into(), &location, ThreadOptions::default(), 2);
        fork.archived_at = Some(3);
        store.insert_session(&fork).unwrap();
        assert!(checked_directory(&store.conn.lock(), id, "first", &bin).is_err());
        store.delete_session("first").unwrap();
        assert!(store.move_to_trash(id, path, &bin).is_err());
        store.delete_session("fork").unwrap();
        bin.available = false;
        assert!(store.move_to_trash(id, path, &bin).is_err());
        bin.available = true;
        bin.fail = true;
        assert!(store.move_to_trash(id, path, &bin).is_err());
        bin.fail = false;
        assert!(
            store
                .move_to_trash(id, "different confirmation", &bin)
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(Path::new(path).join("important.txt")).unwrap(),
            "keep"
        );
        assert!(!bin.destination.exists());
        store.move_to_trash(id, path, &bin).unwrap();
        assert_eq!(
            fs::read_to_string(bin.destination.join("important.txt")).unwrap(),
            "keep"
        );
        assert!(!Path::new(path).exists());
        assert!(store.get_directory(id).is_err());
        assert_eq!(
            store
                .allocate_directory(uuid::Uuid::new_v4(), "CON")
                .unwrap()
                .cwd,
            *path
        );
    }

    #[test]
    fn rejects_substitution_even_with_the_same_path_and_contents() {
        let root = tempfile::tempdir().unwrap();
        let (store, location, bin) = setup(root.path());
        let id = location.directory_id().unwrap();
        let path = &location.cwd;
        store.delete_session("first").unwrap();
        let moved = root.path().join("original");
        fs::rename(path, &moved).unwrap();
        fs::create_dir(path).unwrap();
        fs::write(Path::new(path).join("important.txt"), "keep").unwrap();
        assert!(location.checked_cwd().is_err());
        assert!(store.move_to_trash(id, path, &bin).is_err());
        #[cfg(unix)]
        {
            fs::rename(path, root.path().join("replacement")).unwrap();
            std::os::unix::fs::symlink(&moved, path).unwrap();
            assert!(location.checked_cwd().is_err());
            assert!(store.move_to_trash(id, path, &bin).is_err());
        }
        assert!(Path::new(path).join("important.txt").exists());
        assert!(!bin.destination.exists());
    }

    #[test]
    fn overlapping_projects_directories_and_protected_roots_are_never_trashed() {
        for case in [
            "ancestor",
            "descendant",
            "same",
            "independent",
            "root",
            "user",
        ] {
            let root = tempfile::tempdir().unwrap();
            let (store, location, bin) = setup(root.path());
            let id = location.directory_id().unwrap();
            let path = &location.cwd;
            let child = Path::new(path).join("nested");
            fs::create_dir(&child).unwrap();
            match case {
                "independent" => {
                    assert!(
                        store
                            .register_directory(child.to_str().unwrap(), DirectorySource::User)
                            .is_err()
                    );
                    // Inject a conflict directly to exercise the independent
                    // trash safeguard even if registration now rejects it.
                    Store::insert_directory_in(
                        &store.conn.lock(),
                        child.to_str().unwrap().into(),
                        DirectorySource::User,
                        None,
                    )
                    .unwrap();
                }
                "root" => {
                    assert!(
                        store
                            .update_settings(&SettingsUpdate {
                                independent_root: Some(path.clone()),
                                ..Default::default()
                            })
                            .is_err()
                    );
                    store
                        .conn
                        .lock()
                        .execute(
                            "UPDATE settings SET value=?1 WHERE key='independent_root'",
                            [path],
                        )
                        .unwrap();
                }
                "user" => {
                    store
                        .relocate_directory(
                            &crate::core::model::ConversationTarget::session("first"),
                            path,
                            None,
                        )
                        .unwrap();
                }
                _ => {
                    let project = match case {
                        "ancestor" => root.path(),
                        "same" => Path::new(path),
                        _ => &child,
                    };
                    store
                        .add_project(project.to_str().unwrap(), None, None, 1)
                        .unwrap();
                }
            }
            store.delete_session("first").unwrap();
            assert!(store.move_to_trash(id, path, &bin).is_err(), "{case}");
            assert!(Path::new(path).join("important.txt").exists());
            assert!(!bin.destination.exists());
        }
    }

    #[test]
    fn pr35_pending_existing_catalog_protects_workspace() {
        use crate::store::home::Selection;
        let data_a = tempfile::tempdir().unwrap();
        let data_b = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let store = Store::open_desktop(data_a.path(), Selection::Choose(a.path().into())).unwrap();
        store
            .update_settings(&SettingsUpdate {
                independent_root: Some(work.path().to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        let location = accepted(&store, uuid::Uuid::nil(), "first");
        let bin = Bin {
            destination: work.path().join("trash"),
            available: true,
            fail: false,
        };
        let id = location.directory_id().unwrap();
        assert!(checked_directory(&store.conn.lock(), id, "first", &bin).is_ok());

        store
            .update_settings(&SettingsUpdate {
                codex_home: Some(b.path().to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        assert!(checked_directory(&store.conn.lock(), id, "first", &bin).is_ok());
        assert!(!b.path().join("relay").exists());

        // A separate installation has now registered the folder as a project.
        let other = Store::open_desktop(data_b.path(), Selection::Choose(b.path().into())).unwrap();
        other.add_project(&location.cwd, None, None, 1).unwrap();
        drop(other);
        let eligible = checked_directory(&store.conn.lock(), id, "first", &bin).is_ok();
        store.delete_session("first").unwrap();
        let moved = store.move_to_trash(id, &location.cwd, &bin).is_ok();
        assert!(
            !eligible && !moved && Path::new(&location.cwd).exists(),
            "Trash offered = {eligible}, moved to simulated trash = {moved}"
        );
    }

    #[test]
    fn pr35_independent_root_cannot_be_another_homes_conversation() {
        use crate::store::home::Selection;
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        use crate::core::errors::codes;
        use crate::core::model::ConversationTarget;

        let first = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        let root = |dir: &Path| SettingsUpdate {
            independent_root: Some(dir.to_str().unwrap().into()),
            ..Default::default()
        };
        first.update_settings(&root(work.path())).unwrap();
        let location = accepted(&first, uuid::Uuid::nil(), "first");
        drop(first);

        let second = Store::open_desktop(data.path(), Selection::Choose(b.path().into())).unwrap();
        second.update_settings(&root(work.path())).unwrap();
        // Numeric IDs and submission IDs may coincide between catalogs.
        let sibling = accepted(&second, uuid::Uuid::nil(), "second");
        assert_eq!(location.directory_id(), sibling.directory_id());
        assert_ne!(location.cwd, sibling.cwd);
        let path = Path::new(&location.cwd);
        let child = path.join("child");
        fs::create_dir(&child).unwrap();
        let relocate = |dir: &Path| {
            second.relocate_directory(
                &ConversationTarget::session("second"),
                dir.to_str().unwrap(),
                None,
            )
        };
        for other in [path, &child] {
            assert_eq!(
                second.update_settings(&root(other)).unwrap_err().code,
                codes::DIRECTORY_OVERLAP
            );
            assert_eq!(relocate(other).unwrap_err().code, codes::DIRECTORY_OVERLAP);
        }
        #[cfg(unix)]
        {
            let alias = work.path().join("alias");
            std::os::unix::fs::symlink(&child, &alias).unwrap();
            assert_eq!(
                second.update_settings(&root(&alias)).unwrap_err().code,
                codes::DIRECTORY_OVERLAP
            );
            assert_eq!(relocate(&alias).unwrap_err().code, codes::DIRECTORY_OVERLAP);
        }
        // With a different root, only the first catalog prevents claiming
        // the old parent as the second conversation's working folder.
        let new_root = tempfile::tempdir().unwrap();
        second.update_settings(&root(new_root.path())).unwrap();
        assert_eq!(
            relocate(work.path()).unwrap_err().code,
            codes::DIRECTORY_OVERLAP
        );
        let sibling = work.path().join("unrelated");
        fs::create_dir(&sibling).unwrap();
        relocate(&sibling).unwrap();
    }

    #[test]
    fn pr35_old_home_replaced_with_file_should_not_block_unrelated_relocation() {
        use crate::core::model::ConversationTarget;
        use crate::store::home::Selection;
        let data = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let a = parent.path().join("home");
        fs::create_dir(&a).unwrap();
        let b = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        drop(Store::open_desktop(data.path(), Selection::Choose(a.clone())).unwrap());
        let second = Store::open_desktop(data.path(), Selection::Choose(b.path().into())).unwrap();
        second
            .update_settings(&SettingsUpdate {
                independent_root: Some(work.path().to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        let location = accepted(&second, uuid::Uuid::nil(), "first");
        drop(second);

        fs::rename(&a, parent.path().join("renamed")).unwrap();
        fs::write(&a, "file").unwrap();
        let reopened = Store::open_desktop(data.path(), Selection::Saved).unwrap();
        let bin = Bin {
            destination: work.path().join("trash"),
            available: true,
            fail: false,
        };
        let id = location.directory_id().unwrap();
        assert!(checked_directory(&reopened.conn.lock(), id, "first", &bin).is_err());
        let moved = work.path().join("moved");
        fs::rename(location.cwd, &moved).unwrap();
        reopened
            .relocate_directory(
                &ConversationTarget::session("first"),
                moved.to_str().unwrap(),
                None,
            )
            .unwrap();
    }

    #[test]
    fn rereview_cannot_relocate_onto_another_homes_root() {
        use crate::core::model::ConversationTarget;
        use crate::store::home::Selection;
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let root_a = parent.path().join("root");
        fs::create_dir(&root_a).unwrap();
        let root_b = tempfile::tempdir().unwrap();
        let open = |home: &Path, root: &Path| {
            let store = Store::open_desktop(data.path(), Selection::Choose(home.into())).unwrap();
            store
                .update_settings(&SettingsUpdate {
                    independent_root: Some(root.to_str().unwrap().into()),
                    ..Default::default()
                })
                .unwrap();
            store
        };
        drop(open(a.path(), &root_a));
        let second = open(b.path(), root_b.path());
        let original = accepted(&second, uuid::Uuid::nil(), "second");
        fs::rename(&original.cwd, root_b.path().join("moved")).unwrap();
        let relocate = |dir: &Path| {
            second.relocate_directory(
                &ConversationTarget::session("second"),
                dir.to_str().unwrap(),
                None,
            )
        };
        for forbidden in [root_a.as_path(), parent.path()] {
            assert_eq!(
                relocate(forbidden).unwrap_err().code,
                crate::core::errors::codes::DIRECTORY_OVERLAP
            );
        }
        let child = root_a.join("moved");
        fs::create_dir(&child).unwrap();
        relocate(&child).unwrap();
        drop(second);
        let first = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        let allocated = first
            .allocate_directory(uuid::Uuid::new_v4(), "test")
            .unwrap();
        assert_ne!(Path::new(&allocated.cwd), child);
    }

    #[test]
    fn rereview_bad_previous_catalog_does_not_prevent_manual_relocation() {
        use crate::core::model::ConversationTarget;
        use crate::store::home::Selection;
        let data = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let store = Store::open_desktop(data.path(), Selection::Choose(b.path().into())).unwrap();
        store
            .update_settings(&SettingsUpdate {
                independent_root: Some(work.path().to_str().unwrap().into()),
                ..Default::default()
            })
            .unwrap();
        let location = accepted(&store, uuid::Uuid::nil(), "second");
        drop(store);
        drop(Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap());
        fs::write(
            a.path().join("relay").join(crate::store::DATABASE_FILENAME),
            "broken catalog",
        )
        .unwrap();
        assert!(Store::open_desktop(data.path(), Selection::Saved).is_err());
        let moved = work.path().join("moved");
        fs::rename(location.cwd, &moved).unwrap();
        let recovered =
            Store::open_desktop(data.path(), Selection::Choose(b.path().into())).unwrap();
        let bin = Bin {
            destination: work.path().join("trash"),
            available: true,
            fail: false,
        };
        let independent = accepted(&recovered, uuid::Uuid::new_v4(), "third");
        let id = independent.directory_id().unwrap();
        assert!(checked_directory(&recovered.conn.lock(), id, "third", &bin).is_err());
        recovered.delete_session("third").unwrap();
        assert!(recovered.move_to_trash(id, &independent.cwd, &bin).is_err());
        assert!(!bin.destination.exists() && Path::new(&independent.cwd).exists());
        recovered
            .relocate_directory(
                &ConversationTarget::session("second"),
                moved.to_str().unwrap(),
                None,
            )
            .unwrap();
    }
}
