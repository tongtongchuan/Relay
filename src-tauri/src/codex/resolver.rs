use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(not(target_os = "windows"))]
use tokio::process::Command;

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
    if let Some(custom) = custom_path.filter(|value| !value.trim().is_empty()) {
        let expanded = expand_tilde(custom.trim());
        if let Some(found) = candidate_path(&expanded) {
            return Ok(found);
        }
    }

    if let Some(found) = find_on_path(std::env::var_os("PATH").as_deref()) {
        return Ok(found);
    }

    #[cfg(not(target_os = "windows"))]
    if let Some(login_path) = login_shell_path().await
        && let Some(found) = find_on_path(Some(login_path.as_os_str()))
    {
        return Ok(found);
    }

    for candidate in common_locations() {
        if let Some(found) = candidate_path(&candidate) {
            return Ok(found);
        }
    }

    Err(CoreError::new(
        codes::CODEX_MISSING,
        "Codex CLI was not found. Install codex-cli 0.179.0 or newer.",
    ))
}

fn expand_tilde(path: &str) -> PathBuf {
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
async fn login_shell_path() -> Option<std::ffi::OsString> {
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
        Some(std::ffi::OsString::from(
            String::from_utf8_lossy(&output.stdout).into_owned(),
        ))
    } else {
        None
    }
}

/// Probes the installed Codex CLI and verifies its version and app-server handshake. The
/// `codex login status` output is informational only because Codex also supports API keys and
/// custom provider authentication without a CLI login.
pub async fn probe_executable(executable: &Path) -> CodexProbe {
    let version_launch = CodexLaunch::for_executable(
        executable.to_path_buf(),
        vec!["--version".to_string()],
        None,
    );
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

    let login_launch = CodexLaunch::for_executable(
        executable.to_path_buf(),
        vec!["login".to_string(), "status".to_string()],
        None,
    );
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
        launch: CodexLaunch::app_server(executable.to_path_buf(), None),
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
import sys

arg = sys.argv[1] if len(sys.argv) > 1 else ""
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
                    "codexHome": ".",
                    "platformFamily": "unix",
                    "platformOs": "linux",
                },
            }
            print(json.dumps(response), flush=True)
    sys.exit(0)
sys.exit(2)
"#;

    #[cfg(unix)]
    fn fake_codex_executable(directory: &std::path::Path) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = directory.join("codex");
        std::fs::write(
            &path,
            format!("#!/usr/bin/env python3\n{FAKE_CODEX_SCRIPT}"),
        )
        .expect("write fake codex");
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
}
