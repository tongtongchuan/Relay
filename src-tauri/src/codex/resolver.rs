use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(not(target_os = "windows"))]
use tokio::process::Command;

use crate::core::directories::ActiveHome;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::model::{CodexProbe, CodexProbeStatus, MIN_CODEX_VERSION};

use super::process::{CodexLaunch, run_capture};
use super::transport::{Transport, TransportConfig};

/// Limit for each probe command. Codex can take several seconds to start on a slow or busy
/// machine, and giving up too early reports a working installation as broken.
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

pub fn parse_version(output: &str) -> Option<String> {
    let chars: Vec<char> = output.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if !chars[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut parts = Vec::new();
        loop {
            let part_start = index;
            while index < chars.len() && chars[index].is_ascii_digit() {
                index += 1;
            }
            if part_start == index {
                break;
            }
            parts.push(chars[part_start..index].iter().collect::<String>());
            if parts.len() == 3 || index >= chars.len() || chars[index] != '.' {
                break;
            }
            index += 1;
        }
        if parts.len() == 3 {
            let preceded_by_digit = start > 0 && chars[start - 1].is_ascii_digit();
            if !preceded_by_digit {
                return Some(parts.join("."));
            }
        }
        index = start + 1;
    }
    None
}

pub fn version_at_least(current: &str, minimum: &str) -> bool {
    let parse = |value: &str| -> Vec<u64> {
        value
            .trim_start_matches('v')
            .split('.')
            .map(|part| {
                part.chars()
                    .take_while(|ch| ch.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    };
    let mut a = parse(current);
    let mut b = parse(minimum);
    let length = a.len().max(b.len());
    a.resize(length, 0);
    b.resize(length, 0);
    a >= b
}

pub async fn resolve_executable(custom_path: Option<&str>) -> CoreResult<PathBuf> {
    Ok(resolve_for_launch(custom_path).await?.path)
}

pub(crate) struct ResolvedExecutable {
    path: PathBuf,
    search_path: Option<OsString>,
    pub(super) codex_home: Option<ActiveHome>,
}

impl ResolvedExecutable {
    async fn direct(path: PathBuf) -> Self {
        #[cfg(unix)]
        {
            // Leave bare probe names to PATH lookup. Inspecting a matching
            // file in the current directory could select a different shim.
            if path.file_name() == Some(path.as_os_str()) {
                return Self {
                    path,
                    search_path: None,
                    codex_home: None,
                };
            }
            let inherited = std::env::var_os("PATH");
            Self::with_node(path, inherited, login_shell_path()).await
        }
        #[cfg(windows)]
        Self {
            path,
            search_path: None,
            codex_home: None,
        }
    }

    #[cfg(unix)]
    async fn with_node(
        path: PathBuf,
        inherited: Option<OsString>,
        login: impl Future<Output = Option<OsString>>,
    ) -> Self {
        // Only fix npm shims missing their interpreter. Preserve the desktop
        // PATH for native executables, other scripts and working installs.
        let mut dirs: Vec<_> = inherited.iter().flat_map(std::env::split_paths).collect();
        let mut search_path = None;
        let has_node = |dir: &Path| dir.is_absolute() && is_executable_file(&dir.join("node"));
        if is_node_shim(&path) && !dirs.iter().any(|dir| has_node(dir)) {
            let bin = if let Some(dir) = path.parent()
                && has_node(dir)
            {
                Some(dir.to_owned())
            } else {
                login
                    .await
                    .and_then(|value| std::env::split_paths(&value).find(|dir| has_node(dir)))
            };
            if let Some(bin) = bin {
                // Relative and empty entries can refer to the project at
                // launch. Keep their order, but prefer the known interpreter.
                let index = dirs
                    .iter()
                    .position(|dir| dir.is_relative())
                    .unwrap_or(dirs.len());
                dirs.insert(index, bin);
                search_path = std::env::join_paths(dirs).ok();
            }
        }
        Self {
            path,
            search_path,
            codex_home: None,
        }
    }

    fn prepare(&self, mut launch: CodexLaunch) -> CodexLaunch {
        launch.search_path = self.search_path.clone();
        launch.codex_home = self.codex_home.clone();
        launch
    }

    pub(crate) fn app_server(&self, cwd: Option<PathBuf>) -> CodexLaunch {
        self.prepare(CodexLaunch::app_server(self.path.clone(), cwd))
    }
}

#[cfg(unix)]
fn is_node_shim(path: &Path) -> bool {
    use std::io::{BufRead, BufReader, Read};

    const LIMIT: usize = 512;
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut line = Vec::new();
    let mut reader = BufReader::new(file.take((LIMIT + 1) as u64));
    if reader.read_until(b'\n', &mut line).is_err() || line.len() > LIMIT {
        return false;
    }
    let Some(command) = line.strip_prefix(b"#!") else {
        return false;
    };
    let words = command
        .split(|byte| matches!(*byte, b' ' | b'\t' | b'\n'))
        .filter(|word| !word.is_empty());
    words.eq([b"/usr/bin/env".as_slice(), b"node"])
}

pub(crate) async fn resolve_for_launch(
    custom_path: Option<&str>,
) -> CoreResult<ResolvedExecutable> {
    let custom = custom_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .and_then(|value| candidate_path(&expand_tilde(value)));
    if let Some(found) = custom.or_else(|| find_on_path(std::env::var_os("PATH").as_deref())) {
        // Anchor a discovered file before switching cwd, without resolving
        // the shim symlink away from a sibling Node installation.
        #[cfg(unix)]
        let found = std::path::absolute(found)?;
        return Ok(ResolvedExecutable::direct(found).await);
    }

    #[cfg(not(target_os = "windows"))]
    let login_path = login_shell_path().await;
    #[cfg(windows)]
    let login_path: Option<OsString> = None;
    let path = find_on_path(login_path.as_deref())
        .or_else(|| {
            common_locations()
                .iter()
                .find_map(|dir| candidate_path(dir))
        })
        .ok_or_else(|| {
            CoreError::new(
                codes::CODEX_MISSING,
                "Codex CLI was not found. Install codex-cli 0.179.0 or newer.",
            )
        })?;
    #[cfg(unix)]
    {
        let path = std::path::absolute(path)?;
        let inherited = std::env::var_os("PATH");
        let login = std::future::ready(login_path);
        Ok(ResolvedExecutable::with_node(path, inherited, login).await)
    }
    #[cfg(windows)]
    Ok(ResolvedExecutable::direct(path).await)
}

pub(crate) fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        return home_dir().unwrap_or_else(|| PathBuf::from(path));
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"))
        && let Some(home) = home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn executable_names() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        let mut names = vec![
            "codex.exe".to_string(),
            "codex.cmd".to_string(),
            "codex.bat".to_string(),
        ];
        if let Ok(pathext) = std::env::var("PATHEXT") {
            for ext in pathext.split(';').filter(|value| !value.is_empty()) {
                let candidate = format!("codex{}", ext.to_lowercase());
                if !names.contains(&candidate) {
                    names.push(candidate);
                }
            }
        }
        names
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec!["codex".to_string()]
    }
}

fn candidate_path(path: &Path) -> Option<PathBuf> {
    if is_executable_file(path) {
        return Some(path.to_path_buf());
    }
    if path.is_dir() {
        for name in executable_names() {
            let candidate = path.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_on_path(path_value: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let path_value = path_value?;
    for dir in std::env::split_paths(path_value) {
        if let Some(found) = candidate_path(&dir) {
            return Some(found);
        }
        for name in executable_names() {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn common_locations() -> Vec<PathBuf> {
    let mut locations = Vec::new();
    if let Some(home) = home_dir() {
        locations.push(home.join(".local").join("bin"));
        locations.push(home.join("bin"));
        locations.push(home.join(".cargo").join("bin"));
    }
    #[cfg(target_os = "macos")]
    {
        locations.push(PathBuf::from("/opt/homebrew/bin"));
        locations.push(PathBuf::from("/usr/local/bin"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        locations.push(PathBuf::from("/usr/local/bin"));
        locations.push(PathBuf::from("/usr/bin"));
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            locations.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            locations.push(PathBuf::from(local).join("Programs").join("codex"));
        }
    }
    locations
}

#[cfg(not(target_os = "windows"))]
async fn login_shell_path() -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt;

    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let output = Command::new(shell)
        .args(["-lc", "printf %s \"$PATH\""])
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(3), output)
        .await
        .ok()?
        .ok()?;
    if output.status.success() && !output.stdout.is_empty() {
        // Codex discovery accepts relative entries. Only an absolute Node
        // directory can be added to a child's PATH.
        Some(OsString::from_vec(output.stdout))
    } else {
        None
    }
}

/// Probes the installed Codex CLI and verifies its version and app-server handshake. The
/// `codex login status` output is informational only because Codex also supports API keys and
/// custom provider authentication without a CLI login.
pub async fn probe_executable(executable: &Path) -> CodexProbe {
    probe_resolved(&ResolvedExecutable::direct(executable.to_owned()).await).await
}

pub(crate) async fn probe_resolved(resolved: &ResolvedExecutable) -> CodexProbe {
    let executable = &resolved.path;
    let version_launch = resolved.prepare(CodexLaunch::for_executable(
        executable.clone(),
        vec!["--version".to_string()],
        None,
    ));
    let version_output = match run_capture(&version_launch, PROBE_TIMEOUT).await {
        Ok(output) => output,
        Err(error) => {
            return CodexProbe::failed(
                CodexProbeStatus::Error,
                Some(executable.display().to_string()),
                None,
                None,
                error.to_string(),
            );
        }
    };
    let version = parse_version(&version_output.combined());
    let Some(version) = version else {
        return CodexProbe::failed(
            CodexProbeStatus::Error,
            Some(executable.display().to_string()),
            None,
            None,
            "Codex did not return a parseable version",
        );
    };
    if !version_at_least(&version, MIN_CODEX_VERSION) {
        return CodexProbe::failed(
            CodexProbeStatus::VersionTooOld,
            Some(executable.display().to_string()),
            Some(version),
            None,
            format!("Relay requires codex-cli {MIN_CODEX_VERSION} or newer"),
        );
    }

    let login_launch = resolved.prepare(CodexLaunch::for_executable(
        executable.clone(),
        vec!["login".to_string(), "status".to_string()],
        None,
    ));
    let login_status = match run_capture(&login_launch, PROBE_TIMEOUT).await {
        Ok(output) => {
            let login_text = output.combined();
            let login_lower = login_text.to_lowercase();
            let logged_in = output.success && !login_lower.contains("not logged in");
            Some(concise_status(
                &login_text,
                if logged_in {
                    "Logged in"
                } else {
                    "Not logged in"
                },
            ))
        }
        Err(error) => {
            log::debug!("Could not read optional Codex login status: {error}");
            None
        }
    };

    let transport = match Transport::spawn(TransportConfig {
        launch: resolved.app_server(None),
        stderr_log: None,
    })
    .await
    {
        Ok(transport) => transport,
        Err(error) => {
            return CodexProbe::failed(
                CodexProbeStatus::Error,
                Some(executable.display().to_string()),
                Some(version),
                login_status,
                error.to_string(),
            );
        }
    };
    let handshake = transport.initialize().await;
    let _ = transport.close().await;
    match handshake {
        Ok(_) => CodexProbe::ready(executable.display().to_string(), version, login_status),
        Err(error) => CodexProbe::failed(
            CodexProbeStatus::Error,
            Some(executable.display().to_string()),
            Some(version),
            login_status,
            format!("Codex app-server handshake failed: {error}"),
        ),
    }
}

fn concise_status(output: &str, fallback: &str) -> String {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("WARNING"))
        .unwrap_or(fallback);
    line.chars().take(256).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE_CODEX_SCRIPT: &str = r#"import json
import os
import pathlib
import sys

if sys.platform == "win32":
    import ctypes
    from ctypes import wintypes
    get_console = ctypes.windll.kernel32.GetConsoleWindow
    get_console.restype = wintypes.HWND
    visible = ctypes.windll.user32.IsWindowVisible
    visible.argtypes = [wintypes.HWND]
    if visible(get_console()):
        sys.exit("Codex has a visible console")

alternate = pathlib.Path(__file__).with_name("alternate-profile")
if alternate.is_dir():
    os.environ["CODEX_HOME"] = str(alternate)

arg = sys.argv[1] if len(sys.argv) > 1 else ""
trace = pathlib.Path(__file__).with_name("launches")
if trace.exists():
    with trace.open("a", encoding="utf-8", newline="") as log:
        print(arg, os.getenv("CODEX_HOME"), file=log)
if arg == "--version":
    print("codex-cli 0.179.0")
    sys.exit(0)
if arg == "login":
    print("Not logged in")
    sys.exit(1)
if arg == "app-server":
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        message = json.loads(line)
        if message.get("method") == "initialize":
            response = {
                "jsonrpc": "2.0",
                "id": message["id"],
                "result": {
                    "userAgent": "relay-fake/0.179.0",
                    "codexHome": os.getenv("CODEX_HOME", "."),
                    "platformFamily": "unix",
                    "platformOs": "linux",
                },
            }
            print(json.dumps(response), flush=True)
        elif alternate.is_dir() and message.get("method") == "initialized":
            (alternate / "initialized").touch()
        elif message.get("method") == "turn/start":
            pathlib.Path(__file__).with_name("received").touch()
            result = {"turn": {"id": "fresh", "items": [], "status": "inProgress"}}
            print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
        elif message.get("method") == "thread/read":
            error = {"code": -32004, "message": "thread not found"}
            print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "error": error}), flush=True)
        elif "id" in message:
            result = {"data": [], "nextCursor": None, "config": {}}
            print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
    sys.exit(0)
sys.exit(2)
"#;

    #[cfg(unix)]
    fn fake_codex_executable(directory: &std::path::Path) -> std::path::PathBuf {
        fake_script(
            directory,
            "codex",
            &format!("#!/usr/bin/env python3\n{FAKE_CODEX_SCRIPT}"),
        )
    }

    #[cfg(unix)]
    fn fake_script(directory: &Path, name: &str, contents: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = directory.join(name);
        std::fs::write(&path, contents).expect("write fake script");
        let mut permissions = std::fs::metadata(&path)
            .expect("fake codex metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("chmod fake codex");
        path
    }

    #[cfg(windows)]
    fn fake_codex_executable(directory: &std::path::Path) -> std::path::PathBuf {
        let script = directory.join("fake_codex.py");
        std::fs::write(&script, FAKE_CODEX_SCRIPT).expect("write fake codex script");
        let path = directory.join("codex.cmd");
        std::fs::write(
            &path,
            format!("@echo off\r\npython \"{}\" %*\r\n", script.display()),
        )
        .expect("write fake codex shim");
        path
    }

    #[test]
    fn parses_codex_version_output() {
        assert_eq!(parse_version("codex-cli 0.179.0"), Some("0.179.0".into()));
        assert_eq!(
            parse_version("WARNING: something\nv0.180.2-beta"),
            Some("0.180.2".into())
        );
        assert_eq!(parse_version("no version here"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(version_at_least("0.179.0", "0.179.0"));
        assert!(version_at_least("0.180.0", "0.179.0"));
        assert!(version_at_least("1.0.0", "0.179.0"));
        assert!(!version_at_least("0.178.9", "0.179.0"));
        assert!(!version_at_least("0.9.99", "0.179.0"));
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn probe_succeeds_without_cli_login() {
        let directory = tempfile::tempdir().expect("temp dir");
        let executable = fake_codex_executable(directory.path());

        let probe = probe_executable(&executable).await;

        assert_eq!(probe.status, CodexProbeStatus::Ready, "{probe:?}");
        assert!(probe.app_server_ready);
        assert_eq!(probe.login_status.as_deref(), Some("Not logged in"));
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn desktop_probes_and_project_processes_stay_on_the_open_home_until_restart() {
        use crate::core::RelayCore;
        use crate::core::model::SettingsUpdate;
        use crate::store::home::Selection;

        let data = tempfile::tempdir().unwrap();
        let cli = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::Builder::new()
            .prefix("another home ")
            .tempdir()
            .unwrap();
        let inherited = std::env::var_os("CODEX_HOME");
        let executable = fake_codex_executable(cli.path());
        let trace = cli.path().join("launches");
        std::fs::write(&trace, "").unwrap();
        let launches = |dir: &Path| {
            let path =
                crate::core::directories::normalize_directory(dir.to_str().unwrap()).unwrap();
            format!("--version {path}\nlogin {path}\napp-server {path}\n")
        };
        let core =
            RelayCore::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        core.update_settings(SettingsUpdate {
            codex_path: Some(executable.to_string_lossy().into_owned()),
            ..Default::default()
        })
        .await
        .unwrap();
        core.update_settings(SettingsUpdate {
            codex_home: Some(b.path().to_string_lossy().into_owned()),
            ..Default::default()
        })
        .await
        .unwrap();
        assert_eq!(core.probe().await.unwrap().status, CodexProbeStatus::Ready);
        core.list_models().await.unwrap();
        let probe = launches(a.path());
        let a_path =
            crate::core::directories::normalize_directory(a.path().to_str().unwrap()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&trace).unwrap(),
            format!("{probe}{probe}app-server {a_path}\n")
        );
        std::fs::write(&trace, "").unwrap();
        drop(core);

        let core = RelayCore::open_desktop(data.path(), Selection::Saved).unwrap();
        assert_eq!(core.probe().await.unwrap().status, CodexProbeStatus::Ready);
        core.add_project(project.path().to_str().unwrap(), None)
            .await
            .unwrap();
        core.codex_defaults(&crate::core::model::ConversationTarget::project(1))
            .await
            .unwrap();
        let b_path =
            crate::core::directories::normalize_directory(b.path().to_str().unwrap()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&trace).unwrap(),
            format!("{}app-server {b_path}\n", launches(b.path()))
        );
        assert_eq!(std::env::var_os("CODEX_HOME"), inherited);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn login_path_reaches_probes_and_app_server_in_a_project() {
        let cli = tempfile::tempdir().unwrap();
        let runtime = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let shim = fake_script(
            cli.path(),
            "codex",
            &format!("#!/usr/bin/env node\n{FAKE_CODEX_SCRIPT}"),
        );
        let desktop = tempfile::tempdir().unwrap();
        let python = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|dir| dir.join("python3"))
            .find(|path| is_executable_file(path))
            .unwrap();
        std::os::unix::fs::symlink(python, desktop.path().join("python3")).unwrap();
        fake_script(runtime.path(), "node", "#!/bin/sh\nexec python3 \"$@\"\n");
        let login = std::env::join_paths([cli.path(), runtime.path()]).unwrap();
        let inherited = desktop.path().as_os_str().to_owned();
        let login = std::future::ready(Some(login));
        let resolved = ResolvedExecutable::with_node(shim, Some(inherited), login).await;

        let probe = probe_resolved(&resolved).await;
        assert_eq!(probe.status, CodexProbeStatus::Ready, "{probe:?}");
        assert_eq!(probe.login_status.as_deref(), Some("Not logged in"));
        let transport = Transport::spawn(TransportConfig {
            launch: resolved.app_server(Some(project.path().to_owned())),
            stderr_log: None,
        })
        .await
        .unwrap();
        transport.initialize().await.unwrap();
        transport.close().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sibling_node_only_extends_path_for_a_missing_interpreter() {
        let bin = tempfile::tempdir().unwrap();
        let desktop = tempfile::tempdir().unwrap();
        let inherited = Some(desktop.path().as_os_str().to_owned());
        let script = fake_codex_executable(bin.path());
        fake_script(bin.path(), "node", "#!/bin/sh\nexit 0\n");
        let missing = tempfile::tempdir().unwrap();
        let resolve = |path| {
            let login = std::future::ready(Some(missing.path().as_os_str().to_owned()));
            ResolvedExecutable::with_node(path, inherited.clone(), login)
        };
        assert!(resolve(script.clone()).await.search_path.is_none());

        fake_script(bin.path(), "codex", "#!/usr/bin/env node\n");
        let launch = resolve(script.clone()).await.app_server(None);
        let expected = std::env::join_paths([desktop.path(), bin.path()]).unwrap();
        assert_eq!(launch.search_path, Some(expected));

        fake_script(desktop.path(), "node", "#!/bin/sh\nexit 0\n");
        assert!(resolve(script).await.search_path.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn matches_only_complete_env_node_shebangs() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("codex");
        for line in [
            "#!/usr/bin/env  node\n",
            "#! \t/usr/bin/env\tnode \t\n",
            "#!/usr/bin/env node",
        ] {
            std::fs::write(&file, line).unwrap();
            assert!(is_node_shim(&file), "{line:?}");
        }
        for line in [
            "#!/usr/bin/env node-custom\n",
            "#!/usr/bin/env node extra\n",
            "#!/usr/bin/env\nnode\n",
            "#!/usr/bin/envnode\n",
            "#!/bin/sh\n#!/usr/bin/env node\n",
        ] {
            std::fs::write(&file, line).unwrap();
            assert!(!is_node_shim(&file), "{line:?}");
        }
        let long = format!("#!/usr/bin/env node{}extra\n", " ".repeat(512));
        std::fs::write(&file, long).unwrap();
        assert!(!is_node_shim(&file));
        std::fs::write(&file, b"#!/usr/bin/env node\n\xff").unwrap();
        assert!(is_node_shim(&file));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn absolute_node_fallback_precedes_relative_entries() {
        let cli = tempfile::tempdir().unwrap();
        let desktop = tempfile::tempdir().unwrap();
        let runtime = tempfile::tempdir().unwrap();
        let shim = fake_script(cli.path(), "codex", "#!/usr/bin/env node\n");
        fake_script(runtime.path(), "node", "#!/bin/sh\nexit 0\n");
        let relative = Path::new("tools");
        let empty = Path::new("");
        let paths = [desktop.path(), relative, empty, cli.path()];
        let inherited = Some(std::env::join_paths(paths).unwrap());
        let login = std::env::join_paths([relative, runtime.path()]).unwrap();
        let resolve = || {
            let shell = std::future::ready(Some(login.clone()));
            ResolvedExecutable::with_node(shim.clone(), inherited.clone(), shell)
        };
        let expected = [desktop.path(), runtime.path(), relative, empty, cli.path()];
        let expected = std::env::join_paths(expected).unwrap();
        assert_eq!(resolve().await.search_path, Some(expected));
        fake_script(cli.path(), "node", "#!/bin/sh\nexit 0\n");
        assert!(resolve().await.search_path.is_none());
    }

    #[cfg(any(unix, windows))]
    #[tokio::test]
    async fn pr35_wrapper_cannot_reconcile_another_homes_sessions() {
        use crate::core::RelayCore;
        use crate::core::model::{ConversationTarget, Session, SettingsUpdate};
        use crate::store::{Store, home::Selection};

        let data = tempfile::tempdir().unwrap();
        let cli = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = cli.path().join("alternate-profile");
        std::fs::create_dir(&b).unwrap();
        // A profile-specific launcher pins a different home. Its catalog is empty.
        let wrapper = fake_codex_executable(cli.path());
        let store = Store::open_desktop(data.path(), Selection::Choose(a.path().into())).unwrap();
        store
            .add_project(cli.path().to_str().unwrap(), None, None, 1)
            .unwrap();
        let loc = store
            .resolve_target(&ConversationTarget::project(1))
            .unwrap()
            .unwrap();
        store
            .insert_session(&Session::new("first".into(), &loc, Default::default(), 1))
            .unwrap();
        store
            .update_settings(&SettingsUpdate {
                codex_path: Some(wrapper.to_str().unwrap().to_owned()),
                ..Default::default()
            })
            .unwrap();
        let engine = crate::codex::engine::ProcessCodexEngine::new()
            .with_codex_home(store.active_home().unwrap().clone());
        engine.set_custom_path(Some(wrapper.to_str().unwrap().to_owned()));
        drop(store);

        let core = RelayCore::open_desktop(data.path(), Selection::Saved).unwrap();
        core.bootstrap().await;
        let probe = core.probe().await.unwrap();
        assert_eq!(probe.status, CodexProbeStatus::Error);
        assert!(!core.visible_session("first").unwrap().missing);
        assert_eq!(
            engine.read_defaults(&loc.cwd).await.unwrap_err().code,
            codes::CODEX_HOME_CHANGED
        );
        let fork = engine.prepare_fork(&loc.cwd).await;
        assert_eq!(fork.err().unwrap().code, codes::CODEX_HOME_CHANGED);
        assert!(!b.join("initialized").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pr35_reject_replaced_active_home_at_same_path() {
        use crate::core::RelayCore;
        use crate::core::model::SettingsUpdate;
        use crate::store::home::Selection;
        let data = tempfile::tempdir().unwrap();
        let cli = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let a = parent.path().join("home");
        std::fs::create_dir(&a).unwrap();
        let fake = fake_codex_executable(cli.path());
        let core = RelayCore::open_desktop(data.path(), Selection::Choose(a.clone())).unwrap();
        core.update_settings(SettingsUpdate {
            codex_path: Some(fake.to_str().unwrap().to_owned()),
            ..Default::default()
        })
        .await
        .unwrap();
        core.add_project(cli.path().to_str().unwrap(), None)
            .await
            .unwrap();
        assert_eq!(core.probe().await.unwrap().status, CodexProbeStatus::Ready);

        let trace = cli.path().join("launches");
        std::fs::write(&trace, "").unwrap();
        std::fs::rename(&a, parent.path().join("old")).unwrap();
        std::fs::create_dir(&a).unwrap();
        assert_eq!(core.list_projects().await.unwrap().len(), 1);
        assert_eq!(core.probe().await.unwrap().status, CodexProbeStatus::Error);
        assert_eq!(std::fs::read_to_string(trace).unwrap(), "");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rereview_live_server_checks_its_alias_and_can_retry_after_restore() {
        use crate::codex::{ProcessCodexEngine, transport::RequestFailure};
        use crate::store::{Store, home::Selection};

        let data = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let cli = tempfile::tempdir().unwrap();
        let wrapper = fake_codex_executable(cli.path());
        let alias = cli.path().join("alternate-profile");
        std::os::unix::fs::symlink(home.path(), &alias).unwrap();
        let store =
            Store::open_desktop(data.path(), Selection::Choose(home.path().into())).unwrap();
        let engine =
            ProcessCodexEngine::new().with_codex_home(store.active_home().unwrap().clone());
        engine.set_custom_path(Some(wrapper.to_str().unwrap().into()));
        let transport = engine.spawn_initialized(None).await.unwrap();
        // The initialized notification has no reply. Wait for a round trip
        // before replacing the alias used by the server's handshake marker.
        transport
            .request_value("config/read", serde_json::json!({}), None)
            .await
            .unwrap();
        assert!(home.path().join("initialized").is_file());

        let send = || {
            transport.request_with_outcome(
                "turn/start",
                serde_json::json!({"threadId": "first", "input": []}),
                None,
            )
        };
        std::fs::remove_file(&alias).unwrap();
        std::fs::create_dir(&alias).unwrap();
        assert!(
            matches!(send().await, Err(RequestFailure::Rejected(e)) if e.code == codes::CODEX_HOME_CHANGED)
        );
        assert!(!cli.path().join("received").exists());
        std::fs::remove_dir(&alias).unwrap();
        std::os::unix::fs::symlink(home.path(), &alias).unwrap();
        send().await.map_err(CoreError::from).unwrap();
        transport.close().await;
        assert!(cli.path().join("received").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rereview_live_server_rejects_replaced_home_before_delivery() {
        use crate::codex::engine::ProcessCodexEngine;
        use crate::codex::transport::RequestFailure;
        use crate::store::{Store, home::Selection};
        let data = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let cli = tempfile::tempdir().unwrap();
        let home = parent.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let wrapper = fake_codex_executable(cli.path());
        let store = Store::open_desktop(data.path(), Selection::Choose(home.clone())).unwrap();
        let engine =
            ProcessCodexEngine::new().with_codex_home(store.active_home().unwrap().clone());
        engine.set_custom_path(Some(wrapper.to_str().unwrap().into()));
        let transport = engine.spawn_initialized(None).await.unwrap();
        std::fs::rename(&home, parent.path().join("old")).unwrap();
        std::fs::create_dir(&home).unwrap();
        assert_ne!(engine.probe().await.status, CodexProbeStatus::Ready);
        let result = transport
            .request_with_outcome(
                "turn/start",
                serde_json::json!({"threadId":"first","input":[{"type":"text","text":"test"}]}),
                None,
            )
            .await;
        transport.close().await;
        assert!(
            !cli.path().join("received").exists(),
            "live server received turn in replacement home, acknowledged = {}",
            result.is_ok()
        );
        assert!(
            matches!(result, Err(RequestFailure::Rejected(e)) if e.code == codes::CODEX_HOME_CHANGED)
        );
    }
}
