//! Only local filesystem paths cross this interface. Message links cannot
//! choose the working directory, the executable or its command-line flags.
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tauri::{AppHandle, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;

use super::{i18n::ShellLanguage, state::AppState};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{ConversationTarget, SourceEditor};

pub mod images;

fn unavailable() -> CoreError {
    CoreError::new(codes::FILE_UNAVAILABLE, "Could not open local file")
}

fn unsafe_path() -> CoreError {
    CoreError::new(codes::FILE_UNSAFE, "This path cannot be opened")
}

fn local_path(path: &str) -> CoreResult<&Path> {
    let drive =
        matches!(path.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    if path.is_empty()
        || path.starts_with(['/', '\\']) && path[1..].starts_with(['/', '\\'])
        || (!drive
            && path
                .split(['/', '\\'])
                .next()
                .is_some_and(|part| part.contains(':')))
        || (cfg!(windows) && path[if drive { 2 } else { 0 }..].contains(':'))
        || path.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(unsafe_path());
    }
    Ok(Path::new(path))
}

fn canonical(path: &Path) -> CoreResult<String> {
    let path = path
        .canonicalize()
        .map_err(|_| unavailable())?
        .into_os_string()
        .into_string()
        .map_err(|_| unavailable())?;
    #[cfg(windows)]
    let path = crate::core::directories::strip_windows_verbatim_prefix(&path);
    local_path(&path)?;
    Ok(path)
}

struct LocalFile {
    path: String,
    outside: bool,
}

impl LocalFile {
    async fn approve(self, confirm: impl AsyncFnOnce(&str) -> bool) -> CoreResult<Option<String>> {
        if self.outside && !confirm(&self.path).await {
            return Ok(None);
        }
        // Only open the canonical name that was approved. A directory
        // replaced by a symlink during confirmation cannot redirect it.
        let resolved = Path::new(&self.path);
        if canonical(resolved)? != self.path || !(resolved.is_file() || resolved.is_dir()) {
            return Err(unavailable());
        }
        Ok(Some(self.path))
    }
}

fn resolve(cwd: Option<&str>, requested: &str) -> CoreResult<LocalFile> {
    local_path(requested)?;
    let requested = crate::codex::resolver::expand_tilde(requested);
    let path = if requested.is_absolute() {
        requested
    } else {
        Path::new(cwd.ok_or_else(unavailable)?).join(requested)
    };
    let path = canonical(&path)?;
    let outside = !cwd.is_some_and(|root| Path::new(&path).starts_with(root));
    Ok(LocalFile { path, outside })
}

fn resolve_for(
    state: &AppState,
    target: &ConversationTarget,
    requested: &str,
) -> CoreResult<LocalFile> {
    let location = state.core.resolve_target(target)?;
    // A missing or redirected workspace must never grant automatic access.
    let cwd = location.as_ref().and_then(|l| l.checked_cwd().ok());
    resolve(cwd, requested)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn source_file(path: &Path, line: Option<u32>) -> bool {
    const SOURCE_EXTENSIONS: &[&str] = &[
        "c", "h", "cc", "cpp", "hpp", "cs", "css", "dart", "ex", "exs", "go", "html", "htm",
        "java", "js", "cjs", "mjs", "jsx", "json", "jsonc", "kt", "kts", "lua", "m", "mm", "php",
        "py", "pyi", "r", "rb", "rs", "scala", "scss", "sh", "bash", "sql", "svelte", "swift",
        "toml", "ts", "tsx", "mts", "cts", "vue", "xml", "yaml", "yml", "zig", "zsh", "ps1",
    ];
    let ext = extension(path);
    SOURCE_EXTENSIONS.contains(&ext.as_str())
        || (line.is_some() && matches!(ext.as_str(), "md" | "mdx" | "log" | "txt" | "rst"))
        || matches!(
            path.file_name().and_then(|n| n.to_str()),
            Some("Makefile" | "Dockerfile" | "CMakeLists.txt")
        )
}

fn editor_command(
    editor: SourceEditor,
    path: &str,
    line: Option<u32>,
) -> Option<tokio::process::Command> {
    let program = match editor {
        SourceEditor::VsCode => "code",
        SourceEditor::Cursor => "cursor",
        SourceEditor::Zed => "zed",
        SourceEditor::System => return None,
    };
    let mut command = tokio::process::Command::new(editor_program(program));
    if let Some(line) = line.filter(|&line| line > 0) {
        if editor != SourceEditor::Zed {
            command.arg("--goto");
        }
        command.arg(format!("{path}:{line}"));
    } else {
        command.arg(path);
    }
    Some(command)
}

fn editor_program(name: &str) -> PathBuf {
    // Desktop launchers often inherit a narrower PATH than the user's shell.
    #[cfg(target_os = "macos")]
    {
        let app = match name {
            "code" => "Visual Studio Code",
            "cursor" => "Cursor",
            _ => "Zed",
        };
        let bin = PathBuf::from(format!(
            "/Applications/{app}.app/Contents/Resources/app/bin/{name}"
        ));
        if bin.is_file() {
            return bin;
        }
    }
    #[cfg(windows)]
    {
        let folder = match name {
            "code" => "Microsoft VS Code",
            "cursor" => "Cursor",
            _ => "Zed",
        };
        for root in [
            dirs::data_local_dir().map(|d| d.join("Programs")),
            std::env::var_os("ProgramFiles").map(PathBuf::from),
        ]
        .into_iter()
        .flatten()
        {
            let bin = root.join(folder).join(format!("{name}.exe"));
            if bin.is_file() {
                return bin;
            }
        }
    }
    name.into()
}

async fn launch_editor(mut command: tokio::process::Command) -> bool {
    use tokio::time::{Duration, timeout};

    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    // A launcher may signal failure immediately. A long-lived editor should
    // not hold the link busy or trigger a second open.
    match timeout(Duration::from_secs(1), child.wait()).await {
        Ok(result) => result.is_ok_and(|status| status.success()),
        Err(_) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
            true
        }
    }
}

fn ensure_document(path: &Path) -> CoreResult<()> {
    // The OS opener can execute applications and shortcuts, including
    // shortcuts to remote resources. Never use it to launch those.
    const LAUNCHERS: &[&str] = &[
        "app", "bat", "cmd", "com", "command", "desktop", "exe", "hta", "lnk", "msi", "pif", "ps1",
        "scr", "url", "vbs", "webloc", "workflow", "wsf",
    ];
    let ext = extension(path);
    if path.is_dir() && ext != "app" {
        return Ok(());
    }
    if LAUNCHERS.contains(&ext.as_str()) || (cfg!(windows) && matches!(ext.as_str(), "js" | "jse"))
    {
        return Err(unsafe_path());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = path.metadata().map_err(|_| unavailable())?;
        if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
            return Err(unsafe_path());
        }
    }
    Ok(())
}

async fn confirm_outside(app: &AppHandle, language: ShellLanguage, path: &str) -> bool {
    let (question, open, cancel) = match language {
        ShellLanguage::En => (
            "Open this path outside the working folder?",
            "Open",
            "Cancel",
        ),
        ShellLanguage::ZhCn => ("要打开工作目录以外的路径吗？", "打开", "取消"),
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .message(format!("{question}\n\n{path}"))
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            open.into(),
            cancel.into(),
        ))
        .show(move |ok| {
            let _ = tx.send(ok);
        });
    rx.await.unwrap_or(false)
}

#[tauri::command]
pub async fn shell_open_file(
    app: AppHandle,
    state: State<'_, AppState>,
    target: ConversationTarget,
    path: String,
    line: Option<u32>,
) -> CoreResult<()> {
    let editor = state.core.get_settings().await?.source_editor;
    let file = resolve_for(&state, &target, &path)?;
    let language = *state.language.read();
    let Some(path) = file
        .approve(async |path| confirm_outside(&app, language, path).await)
        .await?
    else {
        return Ok(());
    };
    let resolved = Path::new(&path);
    if resolved.is_file()
        && source_file(resolved, line)
        && let Some(command) = editor_command(editor, &path, line)
        && launch_editor(command).await
    {
        return Ok(());
    }
    if canonical(resolved)? != path {
        return Err(unavailable());
    }
    ensure_document(resolved)?;
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|_| unavailable())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_paths_and_checks_complete_canonical_components() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().join("repo");
        let other = root.path().join("repo-not-a-child");
        std::fs::create_dir(&cwd).unwrap();
        std::fs::create_dir(&other).unwrap();
        let inside = cwd.join("a b.ts");
        std::fs::write(&inside, "hello").unwrap();
        let base = canonical(&cwd).unwrap();
        let file = resolve(Some(&base), "./a b.ts").unwrap();
        assert!(!file.outside);
        assert_eq!(file.path, canonical(&inside).unwrap());
        assert!(resolve(Some(&base), "../repo-not-a-child").unwrap().outside);
        assert!(resolve(None, &file.path).unwrap().outside);
        assert!(resolve(None, "a b.ts").is_err());
        assert!(resolve(Some(&base), "missing").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, cwd.join("link")).unwrap();
            let target = resolve(Some(&base), "link").unwrap();
            assert!(target.outside);
            assert_eq!(target.path, canonical(&other).unwrap());
            std::os::unix::fs::symlink(&inside, other.join("back")).unwrap();
            assert!(!resolve(Some(&base), "link/back").unwrap().outside);
        }
    }

    #[tokio::test]
    async fn outside_requires_approval_for_the_canonical_destination() {
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("repo");
        let report = root.path().join("report.pdf");
        std::fs::create_dir(&local).unwrap();
        std::fs::write(&report, "test").unwrap();
        let base = canonical(&local).unwrap();
        let expected = canonical(&report).unwrap();
        let outside = || resolve(Some(&base), "../report.pdf").unwrap();
        let cancelled = outside()
            .approve(async |path| {
                assert_eq!(path, expected);
                false
            })
            .await
            .unwrap();
        assert!(cancelled.is_none());
        let approved = outside().approve(async |_| true).await.unwrap();
        assert_eq!(approved, Some(expected));
        let inside = resolve(Some(&base), ".").unwrap();
        assert_eq!(
            inside
                .approve(async |_| panic!("unexpected prompt"))
                .await
                .unwrap(),
            Some(base.clone())
        );
        #[cfg(unix)]
        {
            let changed = outside()
                .approve(async |_| {
                    std::fs::remove_file(&report).unwrap();
                    std::os::unix::fs::symlink(&local, &report).unwrap();
                    true
                })
                .await;
            assert!(changed.is_err());
        }
    }

    #[test]
    fn rejects_resources_and_launchers() {
        for path in [
            "file://host/share",
            "https://a.b",
            "//remote/share",
            r"\\server\folder",
            "blob:a",
            "a\nb",
            "javascript:foo",
            "a\u{202e}b",
        ] {
            assert!(local_path(path).is_err(), "{path}");
        }
        for path in ["run.Exe", "jump.lnk", "shortcut.desktop", "run.app"] {
            assert_eq!(
                ensure_document(Path::new(path)).unwrap_err().code,
                codes::FILE_UNSAFE
            );
        }
    }

    #[tokio::test]
    async fn editor_uses_individual_arguments_and_handles_missing_launcher() {
        let path = "/folder with spaces/a=$(literal).ts";
        assert!(source_file(Path::new(path), None));
        assert!(!source_file(Path::new("/folder/report.pdf"), Some(12)));
        assert!(source_file(Path::new("README.md"), Some(12)));
        assert!(!source_file(Path::new("README.md"), None));
        let command = editor_command(SourceEditor::VsCode, path, Some(42)).unwrap();
        assert_eq!(
            command.as_std().get_args().collect::<Vec<_>>(),
            vec!["--goto", "/folder with spaces/a=$(literal).ts:42"]
        );
        let command = editor_command(SourceEditor::Zed, path, Some(12)).unwrap();
        assert_eq!(command.as_std().get_args().count(), 1);
        assert!(editor_command(SourceEditor::System, path, Some(23)).is_none());
        let root = tempfile::tempdir().unwrap();
        assert!(!launch_editor(tokio::process::Command::new(root.path().join("missing"))).await);
    }
}
