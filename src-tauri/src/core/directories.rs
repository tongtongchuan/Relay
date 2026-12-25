use std::path::{Path, PathBuf};

use super::errors::{CoreError, CoreResult, codes};
use super::model::SessionLocation;

impl SessionLocation {
    /// Revalidate at the point of use. Drafts and history must remain
    /// accessible even when the working directory is offline.
    pub fn checked_cwd(&self) -> CoreResult<&str> {
        let invalid = |err| {
            if self.directory.is_some() {
                directory_error(Path::new(&self.cwd))
            } else {
                err
            }
        };
        let canonical = normalize_directory(&self.cwd).map_err(invalid)?;
        if canonical != self.cwd
            || self
                .directory
                .as_ref()
                .and_then(|d| d.identity.as_ref())
                .is_some_and(|expected| {
                    !directory_identity(Path::new(&canonical))
                        .is_ok_and(|id| id.record() == *expected)
                })
        {
            return Err(invalid(CoreError::new(
                codes::PROJECT_PATH_INVALID,
                "Working directory has changed",
            )));
        }
        Ok(&self.cwd)
    }
}

/// Canonicalizes a directory for storage and deduplication across platforms.
pub fn normalize_directory(path: &str) -> CoreResult<String> {
    if path.trim().is_empty() {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Directory path is empty",
        ));
    }

    let canonical = std::fs::canonicalize(Path::new(path)).map_err(|error| {
        CoreError::new(codes::PROJECT_PATH_INVALID, "Directory does not exist")
            .with_detail(error.to_string())
    })?;
    if !canonical.is_dir() {
        return Err(CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Path is not a directory",
        ));
    }

    let normalized = canonical.into_os_string().into_string().map_err(|_| {
        CoreError::new(
            codes::PROJECT_PATH_INVALID,
            "Directory path must be valid UTF-8",
        )
    })?;
    #[cfg(windows)]
    let normalized = strip_windows_verbatim_prefix(&normalized);
    Ok(normalized)
}

/// Converts Windows verbatim canonical paths back into the ordinary drive or UNC form
/// expected by Codex and by path comparisons elsewhere in Relay.
#[cfg(any(windows, test))]
fn strip_windows_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return rest.to_string();
    }
    path.to_string()
}

pub(crate) fn default_project_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .to_string()
}

pub(crate) fn directory_error(path: &Path) -> CoreError {
    CoreError::new(
        codes::DIRECTORY_INVALID,
        "Working directory unavailable or changed",
    )
    .with_detail(path.display().to_string())
}

fn documents_dir() -> Option<PathBuf> {
    // Minimal Linux installations may not have XDG user-dirs configured.
    dirs::document_dir().or_else(|| dirs::home_dir().map(|home| home.join("Documents")))
}

pub(crate) fn create_default_root() -> CoreResult<PathBuf> {
    let docs = documents_dir().ok_or_else(|| directory_error(Path::new("Documents")))?;
    std::fs::create_dir_all(&docs).map_err(|_| directory_error(&docs))?;
    // Only the OS-provided parent may be an alias. The Relay leaf must
    // still pass the same no-redirection check as a stored reservation.
    let canonical = normalize_directory(docs.to_str().ok_or_else(|| directory_error(&docs))?)
        .map_err(|_| directory_error(&docs))?;
    let root = PathBuf::from(canonical).join("Relay");
    std::fs::create_dir_all(&root).map_err(|_| directory_error(&root))?;
    Ok(root)
}

/// Keep the on-disk representation and minimum evidence for recycling here.
/// A file ID alone can be reused after a directory is replaced.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DirectoryIdentity {
    file_id: String,
    birth: u128,
}

impl DirectoryIdentity {
    pub(crate) fn record(&self) -> String {
        format!("{}:{}", self.file_id, self.birth)
    }

    pub(crate) fn verifies(&self, registered: &str) -> bool {
        self.birth != 0 && self.record() == registered
    }
}

#[cfg(unix)]
pub(crate) fn unix_identity(meta: &std::fs::Metadata) -> DirectoryIdentity {
    use std::os::unix::fs::MetadataExt;
    DirectoryIdentity {
        file_id: format!("{}:{}", meta.dev(), meta.ino()),
        birth: birth_time(meta),
    }
}

fn birth_time(meta: &std::fs::Metadata) -> u128 {
    meta.created()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|time| time.as_nanos())
        .unwrap_or(0)
}

pub(crate) fn directory_identity(path: &Path) -> CoreResult<DirectoryIdentity> {
    let meta = path.symlink_metadata().map_err(|_| directory_error(path))?;
    if !meta.is_dir() {
        return Err(directory_error(path));
    }
    #[cfg(unix)]
    {
        Ok(unix_identity(&meta))
    }
    #[cfg(windows)]
    {
        let birth = birth_time(&meta);
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // SAFETY: the handle remains open for the call, and success initializes info.
        let info = unsafe {
            if GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) == 0 {
                return Err(directory_error(path));
            }
            info.assume_init()
        };
        Ok(DirectoryIdentity {
            file_id: format!(
                "{}:{}:{}",
                info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
            ),
            birth,
        })
    }
}

// Both paths must be canonical. Compare ancestor identities as well as
// components so filesystem aliases cannot evade the containment check.
pub(crate) fn contains(parent: &Path, child: &Path) -> CoreResult<bool> {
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

/// The candidate may be a conversation *inside* a protected folder, never
/// that folder itself or an ancestor. Resolve aliases on both sides.
pub(crate) fn check_working_path(
    candidate: &Path,
    configured_root: Option<PathBuf>,
    database_dir: Option<PathBuf>,
) -> CoreResult<()> {
    let protected = [
        dirs::home_dir(),
        dirs::desktop_dir(),
        documents_dir(),
        dirs::download_dir(),
        dirs::public_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
        dirs::audio_dir(),
        dirs::config_dir(),
        dirs::data_dir(),
        dirs::cache_dir(),
        documents_dir().map(|docs| docs.join("Relay")),
        configured_root,
        database_dir,
        std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|p| p.join(".codex"))),
    ];
    if candidate.parent().is_none() {
        return Err(directory_error(candidate));
    }
    for dir in protected.into_iter().flatten() {
        if dir.starts_with(candidate)
            || (dir.try_exists()? && contains(candidate, &dir.canonicalize()?)?)
        {
            return Err(directory_error(candidate));
        }
    }
    Ok(())
}

pub(crate) fn directory_title(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("");
    let safe: String = first
        .chars()
        .take(40)
        .map(|ch| {
            if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
                ' '
            } else {
                ch
            }
        })
        .collect();
    let title = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = title.trim_matches([' ', '.']);
    // The date prefix also prevents DOS device names (CON, AUX, COM1, ...).
    let title = if title.is_empty() { "新对话" } else { title };
    format!("{} {title}", chrono::Local::now().format("%Y-%m-%d"))
}

#[cfg(test)]
mod tests {
    use super::strip_windows_verbatim_prefix;

    #[test]
    fn recycling_requires_birth_time_and_the_registered_identity() {
        let mut id = super::DirectoryIdentity {
            file_id: "1:2".into(),
            birth: 0,
        };
        assert!(!id.verifies(&id.record()));
        id.birth = 3;
        assert!(id.verifies(&id.record()));
        assert!(!id.verifies("1:2:4"));
    }

    #[test]
    fn strips_windows_verbatim_drive_and_unc_prefixes() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\work\relay"),
            r"C:\work\relay"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\relay"),
            r"\\server\share\relay"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"C:\work\relay"),
            r"C:\work\relay"
        );
    }
}
