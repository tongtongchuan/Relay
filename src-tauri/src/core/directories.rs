use std::path::Path;

use super::errors::{CoreError, CoreResult, codes};
use super::model::SessionLocation;

impl SessionLocation {
    /// Revalidate at the point of use. Drafts and history must remain
    /// accessible even when the working directory is offline.
    pub fn checked_cwd(&self) -> CoreResult<&str> {
        let canonical = normalize_directory(&self.cwd)?;
        if canonical != self.cwd {
            return Err(CoreError::new(
                codes::PROJECT_PATH_INVALID,
                "Working directory has changed",
            ));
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
