use std::path::Path;

use super::errors::{CoreError, CoreResult, codes};
use super::model::SessionLocation;

impl SessionLocation {
    /// Revalidate at the point of use. Drafts and history must remain
    /// accessible even when the working directory is offline.
    pub fn checked_cwd(&self) -> CoreResult<&str> {
        let canonical = normalize_directory(&self.cwd)?;
        if !is_same_path(&self.cwd, &canonical) {
            return Err(CoreError::new(
                codes::PROJECT_PATH_INVALID,
                "Working directory has changed",
            ));
        }
        Ok(&self.cwd)
    }
}

/// Windows and macOS find a name whatever its case but report the spelling on
/// disk, so after a case-only rename the stored path still names the same folder.
/// Elsewhere two spellings are two folders.
fn is_same_path(stored: &str, canonical: &str) -> bool {
    stored == canonical
        || (cfg!(any(windows, target_os = "macos"))
            && stored.to_lowercase() == canonical.to_lowercase())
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{SessionLocation, normalize_directory, strip_windows_verbatim_prefix};
    use crate::core::errors::codes;
    use crate::core::model::SessionScope;

    /// A temporary folder under its canonical name, as a stored path would be.
    fn temp_root() -> (tempfile::TempDir, String) {
        let temp = tempfile::tempdir().unwrap();
        let root = normalize_directory(temp.path().to_str().unwrap()).unwrap();
        (temp, root)
    }

    fn location(path: &Path) -> SessionLocation {
        let cwd = path.to_str().unwrap().to_owned();
        SessionLocation {
            scope: SessionScope::Independent,
            roots: vec![cwd.clone()],
            cwd,
            folder_revision: None,
            directory: None,
        }
    }

    fn assert_changed(location: &SessionLocation) {
        let error = location.checked_cwd().unwrap_err();
        assert_eq!(error.code, codes::PROJECT_PATH_INVALID);
        assert_eq!(error.message, "Working directory has changed");
    }

    #[cfg(unix)]
    fn link_directory(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// A junction, unlike a symbolic link, needs no special rights.
    #[cfg(windows)]
    fn link_directory(target: &Path, link: &Path) {
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(output.status.success(), "mklink failed: {output:?}");
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn accepts_a_folder_or_parent_renamed_only_in_case() {
        for (before, after) in [("Parent/Report", "Parent/report"), ("Parent", "parent")] {
            let (_temp, root) = temp_root();
            let root = Path::new(&root);
            let folder = root.join("Parent").join("Report");
            std::fs::create_dir_all(&folder).unwrap();
            let location = location(&folder);

            std::fs::rename(root.join(before), root.join(after)).unwrap();

            // The system now reports another spelling than the stored one.
            assert_ne!(normalize_directory(&location.cwd).unwrap(), location.cwd);
            assert_eq!(location.checked_cwd().unwrap(), location.cwd);
        }
    }

    #[test]
    fn refuses_a_folder_replaced_by_a_link_to_another() {
        let (_temp, root) = temp_root();
        let root = Path::new(&root);
        let folder = root.join("project");
        let other = root.join("other");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&other).unwrap();
        let location = location(&folder);
        assert_eq!(location.checked_cwd().unwrap(), location.cwd);

        std::fs::rename(&folder, root.join("moved")).unwrap();
        link_directory(&other, &folder);
        assert_changed(&location);
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn refuses_a_link_to_a_folder_whose_name_differs_only_in_case() {
        let (_temp, root) = temp_root();
        let root = Path::new(&root);
        let folder = root.join("Report");
        let sibling = root.join("report");
        std::fs::create_dir(&folder).unwrap();
        let location = location(&folder);

        std::fs::rename(&folder, root.join("moved")).unwrap();
        std::fs::create_dir(&sibling).unwrap();
        link_directory(&sibling, &folder);
        assert_changed(&location);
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
