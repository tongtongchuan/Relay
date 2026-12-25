//! A private sibling on the same filesystem. Only ever remove an empty
//! wrapper. Interrupted work and failed restores must remain recoverable.
use std::fs::File;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags, mkdirat, openat, renameat_with, unlinkat};

use crate::core::directories::{DirectoryIdentity, unix_identity};

pub(super) struct Staging {
    pub parent: File,
    pub dir: File,
    pub path: PathBuf,
}

fn open_dir(parent: &File, name: &str) -> io::Result<File> {
    Ok(openat(
        parent,
        name,
        OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY,
        Mode::empty(),
    )?
    .into())
}

impl Staging {
    pub fn create(parent: &Path) -> io::Result<Self> {
        let name = format!(".relay-{}", uuid::Uuid::new_v4());
        let path = parent.join(&name);
        let parent = File::open(parent)?;
        mkdirat(&parent, name.as_str(), Mode::RWXU)?;
        let dir = open_dir(&parent, &name)?;
        let meta = dir.metadata()?;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self { parent, dir, path })
    }

    pub fn publish(&self, name: &str) -> io::Result<DirectoryIdentity> {
        mkdirat(&self.dir, "work", Mode::RWXU)?;
        let work = open_dir(&self.dir, "work")?;
        let identity = unix_identity(&work.metadata()?);
        if let Err(err) = renameat_with(
            &self.dir,
            "work",
            &self.parent,
            name,
            RenameFlags::NOREPLACE,
        ) {
            // This unpublished, empty control directory never served as a cwd.
            let _ = unlinkat(&self.dir, "work", AtFlags::REMOVEDIR);
            return Err(err.into());
        }
        Ok(identity)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let Some(name) = self.path.file_name().and_then(|n| n.to_str()) else {
            return;
        };
        if let Ok(entry) = open_dir(&self.parent, name).and_then(|dir| dir.metadata())
            && let Ok(original) = self.dir.metadata()
            && (entry.dev(), entry.ino()) == (original.dev(), original.ino())
        {
            let _ = unlinkat(&self.parent, name, AtFlags::REMOVEDIR);
        }
    }
}

#[test]
fn publication_cannot_replace_an_existing_folder_or_certify_a_replacement() {
    use crate::core::directories::directory_identity;
    let root = tempfile::tempdir().unwrap();
    let stage = Staging::create(root.path()).unwrap();
    let path = root.path().join("notes");
    std::fs::create_dir(&path).unwrap();
    assert_eq!(
        stage.publish("notes").unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    std::fs::rename(&path, root.path().join("original")).unwrap();
    let identity = stage.publish("notes").unwrap();
    assert_eq!(identity, directory_identity(&path).unwrap());
    std::fs::rename(&path, root.path().join("moved")).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_ne!(identity, directory_identity(&path).unwrap());
}
