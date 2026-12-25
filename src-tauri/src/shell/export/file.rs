use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub(super) fn suggested_name(title: &str) -> String {
    let safe: String = title
        .chars()
        .map(|ch| {
            if ch.is_control()
                || r#"<>:"/\|?*"#.contains(ch)
                || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    // Limit bytes as well as characters (e.g. CJK and emoji on ext4).
    let stem = safe[..safe.floor_char_boundary(200)].trim_matches([' ', '.']);
    let device = stem
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|s| {
            matches!(s, "¹" | "²" | "³") || s.len() == 1 && s.as_bytes()[0].is_ascii_digit()
        });
    let stem = if stem.is_empty() || reserved {
        "Relay"
    } else {
        stem
    };
    format!("{}.md", stem.strip_suffix(".md").unwrap_or(stem))
}

pub(super) fn save(
    picked: Option<PathBuf>,
    confirm: impl FnOnce(&Path) -> bool,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<bool> {
    let Some(mut path) = picked else {
        return Ok(false);
    };
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    {
        path.as_mut_os_string().push(".md");
    }
    let replace = match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() || meta.permissions().readonly() => {
            return Err(io::Error::other(
                "Destination is not a writable regular file",
            ));
        }
        Ok(_) => {
            if !confirm(&path) {
                return Ok(false);
            }
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let mut temporary = NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| io::Error::other("Missing destination directory"))?,
    )?;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    if replace {
        temporary.persist(path)?;
    } else {
        // Never overwrite a file that appeared after the picker closed.
        temporary.persist_noclobber(path)?;
    }
    Ok(true)
}
