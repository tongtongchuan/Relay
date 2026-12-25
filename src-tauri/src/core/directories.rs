use std::path::Path;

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
                    directory_identity(Path::new(&canonical)).as_ref().ok() != Some(expected)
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

pub(crate) fn default_root() -> Option<std::path::PathBuf> {
    dirs::document_dir()
        .or_else(|| {
            // Minimal Linux installations may not have XDG user-dirs configured.
            dirs::home_dir().map(|home| home.join("Documents"))
        })
        .map(|docs| docs.join("Relay"))
}

#[cfg(unix)]
pub(crate) fn unix_identity(meta: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{}:{}:{}", meta.dev(), meta.ino(), birth_time(meta))
}

fn birth_time(meta: &std::fs::Metadata) -> u128 {
    meta.created()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|time| time.as_nanos())
        .unwrap_or(0)
}

pub(crate) fn directory_identity(path: &Path) -> CoreResult<String> {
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
        Ok(format!(
            "{}:{}:{}:{birth}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        ))
    }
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
