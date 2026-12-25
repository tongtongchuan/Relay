//! Only Relay allocations with a verifiable identity are eligible. The UI
//! probe is advisory. The final check runs under a SQLite write transaction.
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::Store;
use crate::core::directories::{default_root, directory_identity, normalize_directory};
use crate::core::errors::{CoreError, CoreResult};

trait Trash {
    fn available(&self, path: &Path) -> bool;
    fn put(&self, path: &Path, identity: &str) -> CoreResult<()>;
}

struct SystemTrash;

// Shell operations which might permanently delete when recycling is unavailable
// cannot satisfy this contract.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl Trash for SystemTrash {
    fn available(&self, _: &Path) -> bool {
        false
    }
    fn put(&self, _: &Path, _: &str) -> CoreResult<()> {
        Err(unsafe_path())
    }
}

fn unsafe_path() -> CoreError {
    CoreError::invalid_request("Cannot safely move this directory to the trash")
}

// Compare components and actual ancestor identities (including bind aliases).
fn contains(parent: &Path, child: &Path) -> CoreResult<bool> {
    if child.starts_with(parent) {
        return Ok(true);
    }
    let key = directory_identity(parent)?;
    for ancestor in child.ancestors() {
        if directory_identity(ancestor)? == key {
            return Ok(true);
        }
    }
    Ok(false)
}

fn checked_directory(
    conn: &Connection,
    id: i64,
    owner: &str,
    trash: &impl Trash,
) -> CoreResult<(PathBuf, String)> {
    let (path, identity): (String, String) = conn.query_row(
        "SELECT path,identity FROM directories WHERE id=?1 AND trashed=0 AND source='relay' AND identity IS NOT NULL
         AND EXISTS (SELECT 1 FROM independent_starts WHERE directory_id=?1 AND phase='accepted')
         AND NOT EXISTS(SELECT 1 FROM sessions WHERE directory_id=?1 AND thread_id<>?2)",
        params![id, owner],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let target = PathBuf::from(&path);
    if target.parent().and_then(Path::parent).is_none()
        || identity.ends_with(":0")
        || normalize_directory(&path)? != path
        || directory_identity(&target)? != identity
        || !trash.available(&target)
    {
        return Err(unsafe_path());
    }
    let mut paths = conn.prepare(
        "SELECT path FROM project_folders UNION SELECT path FROM directories WHERE id<>?1 AND trashed=0
         UNION SELECT candidate FROM independent_starts WHERE candidate IS NOT NULL")?;
    for other in paths.query_map([id], |row| row.get::<_, String>(0))? {
        let other = other?;
        let canonical = normalize_directory(&other)?;
        let other = Path::new(&other);
        if other != Path::new(&canonical) || contains(other, &target)? || contains(&target, other)?
        {
            return Err(unsafe_path());
        }
    }
    let mut protected = vec![
        dirs::home_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::download_dir(),
        dirs::public_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
        dirs::audio_dir(),
        dirs::config_dir(),
        dirs::data_dir(),
        dirs::cache_dir(),
        default_root(),
        std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|p| p.join(".codex"))),
        conn.path()
            .and_then(|p| Path::new(p).parent().map(Path::to_owned)),
    ];
    if let Some(root) = conn
        .query_row(
            "SELECT value FROM settings WHERE key='independent_root'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    {
        protected.push(Some(root.into()));
    }
    for dir in protected.into_iter().flatten() {
        if dir.starts_with(&target)
            || (dir.try_exists()? && contains(&target, &dir.canonicalize()?)?)
        {
            return Err(unsafe_path());
        }
    }
    Ok((target, identity))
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
    use rustix::fs::{RenameFlags, renameat_with};

    // Freedesktop home trash only. Require the desktop's private, existing
    // layout and a same-filesystem atomic move. Never copy or unlink files.
    fn open_trash(path: &Path) -> CoreResult<(File, File)> {
        let root = dirs::data_dir().ok_or_else(unsafe_path)?.join("Trash");
        if root.canonicalize()? != root || path.starts_with(&root) || root.starts_with(path) {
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
                || meta.mode() & 0o077 != 0
                || meta.dev() != dev
            {
                return Err(unsafe_path());
            }
            Ok(file)
        };
        private(&root)?;
        Ok((private(&root.join("files"))?, private(&root.join("info"))?))
    }

    fn fd_path(dir: &File, name: &str) -> PathBuf {
        use std::os::fd::AsRawFd;
        PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name)
    }

    impl Trash for SystemTrash {
        fn available(&self, path: &Path) -> bool {
            open_trash(path).is_ok() && Path::new("/proc/self/fd").is_dir()
        }

        fn put(&self, path: &Path, identity: &str) -> CoreResult<()> {
            put_in(path, identity, open_trash(path)?)
        }
    }

    fn put_in(path: &Path, identity: &str, (files, info): (File, File)) -> CoreResult<()> {
        let parent = File::open(path.parent().ok_or_else(unsafe_path)?)?;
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
        let source = fd_path(&parent, name);
        let check = || -> CoreResult<()> {
            if source.canonicalize()? != path || directory_identity(&source)? != identity {
                return Err(unsafe_path());
            }
            renameat_with(&parent, name, &files, &unique, RenameFlags::NOREPLACE)
                .map_err(std::io::Error::from)?;
            Ok(())
        };
        if let Err(error) = check() {
            // Only the metadata file we created. Never remove work files.
            let _ = std::fs::remove_file(record);
            return Err(error);
        }
        // A concurrent source swap cannot be made conditional in renameat2.
        // Detect it after the atomic claim and restore without overwriting.
        if directory_identity(&fd_path(&files, &unique)).as_deref() != Ok(identity) {
            if renameat_with(&files, &unique, &parent, name, RenameFlags::NOREPLACE).is_ok() {
                let _ = std::fs::remove_file(record);
            }
            return Err(unsafe_path());
        }
        Ok(())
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
        assert!(put_in(&folder, "old identity", handles()).is_err());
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

    fn put(&self, path: &Path, identity: &str) -> CoreResult<()> {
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
            || directory_identity(path)? != identity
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
        DirectorySource, Session, SessionLocation, SettingsUpdate, ThreadOptions,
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
        fn put(&self, path: &Path, identity: &str) -> CoreResult<()> {
            assert!(self.available);
            assert_eq!(directory_identity(path)?, identity);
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
        let location = store.allocate_directory("submission", "CON").unwrap();
        let session = Session::new("first".into(), &location, ThreadOptions::default(), 1);
        store
            .transition_start("submission", "allocated", "starting")
            .unwrap();
        store.register_first_thread("submission", &session).unwrap();
        store
            .transition_start("submission", "created", "uncertain")
            .unwrap();
        store.accept_first_turn("submission", 100).unwrap();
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
        assert_eq!(store.allocate_directory("next", "CON").unwrap().cwd, *path);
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
                    store
                        .register_directory(child.to_str().unwrap(), DirectorySource::User)
                        .unwrap();
                }
                "root" => {
                    store
                        .update_settings(&SettingsUpdate {
                            independent_root: Some(path.clone()),
                            ..Default::default()
                        })
                        .unwrap();
                }
                "user" => {
                    store
                        .relocate_directory(
                            &crate::core::model::ConversationTarget::session("first"),
                            path,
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
}
