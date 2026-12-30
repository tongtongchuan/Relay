use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use crate::core::directories::ActiveHome;
use crate::core::errors::{CoreError, CoreResult, codes};

const STDERR_TAIL_LIMIT_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexLaunch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub(super) codex_home: Option<ActiveHome>,
    pub(crate) raw_args: Option<String>,
    pub(crate) search_path: Option<std::ffi::OsString>,
}

impl CodexLaunch {
    pub fn app_server(executable: PathBuf, cwd: Option<PathBuf>) -> Self {
        Self::for_executable(
            executable,
            vec!["app-server".to_string(), "--stdio".to_string()],
            cwd,
        )
    }

    /// Builds a launch for an executable, wrapping Windows .cmd/.bat shims through
    /// the configured command interpreter so PATHEXT resolution works on Windows.
    pub fn for_executable(executable: PathBuf, args: Vec<String>, cwd: Option<PathBuf>) -> Self {
        #[cfg(target_os = "windows")]
        {
            let is_batch = executable
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
                .unwrap_or(false);
            if is_batch {
                let comspec = std::env::var_os("COMSPEC")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("cmd.exe"));
                let raw_args = windows_batch_command(&executable, &args);
                return Self {
                    program: comspec,
                    args: Vec::new(),
                    cwd,
                    env: Vec::new(),
                    codex_home: None,
                    raw_args: Some(raw_args),
                    search_path: None,
                };
            }
        }
        Self {
            program: executable,
            args,
            cwd,
            env: Vec::new(),
            codex_home: None,
            raw_args: None,
            search_path: None,
        }
    }

    pub fn custom(program: PathBuf, args: Vec<String>, cwd: Option<PathBuf>) -> Self {
        Self {
            program,
            args,
            cwd,
            env: Vec::new(),
            codex_home: None,
            raw_args: None,
            search_path: None,
        }
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub(crate) fn command(&self, stdin: Stdio) -> CoreResult<Command> {
        let mut command = Command::new(&self.program);
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);

        #[cfg(windows)]
        if let Some(raw_args) = &self.raw_args {
            // Batch shims need cmd.exe parsing without another round of CRT quoting.
            command.raw_arg(raw_args);
        }
        command
            .args(&self.args)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(cwd) = &self.cwd {
            command.current_dir(cwd);
        }
        if let Some(path) = &self.search_path {
            command.env("PATH", path);
        }
        for (key, value) in &self.env {
            command.env(key, value);
        }
        if let Some(home) = &self.codex_home {
            home.check()?;
            command.env("CODEX_HOME", &home.info.path);
        }
        Ok(command)
    }
}

/// Formats the complete argument list passed to `cmd.exe` via `raw_arg`.
///
/// With `/S`, cmd strips one leading and trailing quote pair, leaving the
/// executable quoted while preserving each argument's quoting rules.
#[cfg(any(target_os = "windows", test))]
fn windows_batch_command(executable: &std::path::Path, args: &[String]) -> String {
    let mut command = windows_quote_arg(&executable.to_string_lossy(), true);
    for arg in args {
        command.push(' ');
        command.push_str(&windows_quote_arg(arg, false));
    }
    format!("/D /S /C \"{command}\"")
}

#[cfg(any(target_os = "windows", test))]
fn windows_quote_arg(value: &str, always_quote: bool) -> String {
    let needs_quotes = always_quote
        || value.is_empty()
        || value.chars().any(|ch| {
            ch.is_whitespace() || matches!(ch, '&' | '|' | '<' | '>' | '(' | ')' | '^' | '%' | '!')
        });
    if needs_quotes {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub exit_code: Option<i32>,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn combined(&self) -> String {
        if self.stdout.trim().is_empty() {
            self.stderr.clone()
        } else if self.stderr.trim().is_empty() {
            self.stdout.clone()
        } else {
            format!("{}\n{}", self.stdout.trim_end(), self.stderr.trim())
        }
    }
}

pub async fn run_capture(launch: &CodexLaunch, timeout: Duration) -> CoreResult<CommandOutput> {
    let mut command = launch.command(Stdio::null())?;
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            CoreError::new(
                codes::CODEX_MISSING,
                "The codex executable could not be found",
            )
            .with_detail(error.to_string())
        } else {
            CoreError::new(
                codes::CODEX_UNAVAILABLE,
                "Could not start the codex executable",
            )
            .with_detail(error.to_string())
        }
    })?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_task = tokio::spawn(async move { read_pipe(stdout).await });
    let stderr_task = tokio::spawn(async move { read_pipe(stderr).await });

    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(result) => result.map_err(|error| {
            CoreError::new(codes::CODEX_PROCESS_EXITED, "codex exited unexpectedly")
                .with_detail(error.to_string())
        })?,
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Err(CoreError::new(
                codes::CODEX_UNAVAILABLE,
                "codex command timed out",
            ));
        }
    };

    let stdout = stdout_task.await.unwrap_or_default();
    let stderr = stderr_task.await.unwrap_or_default();

    Ok(CommandOutput {
        exit_code: status.code(),
        success: status.success(),
        stdout,
        stderr,
    })
}

async fn read_pipe<R>(pipe: Option<R>) -> String
where
    R: tokio::io::AsyncRead + Unpin,
{
    let Some(pipe) = pipe else {
        return String::new();
    };
    let mut reader = tokio::io::BufReader::new(pipe);
    let mut bytes = Vec::new();
    let _ = tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut bytes).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

#[derive(Debug, Default)]
pub struct StderrBuffer {
    bytes: String,
}

impl StderrBuffer {
    pub fn push(&mut self, chunk: &str) {
        self.bytes.push_str(chunk);
        if self.bytes.len() > STDERR_TAIL_LIMIT_BYTES {
            let mut start = self.bytes.len() - STDERR_TAIL_LIMIT_BYTES;
            while start < self.bytes.len() && !self.bytes.is_char_boundary(start) {
                start += 1;
            }
            self.bytes.drain(..start);
        }
    }

    pub fn tail(&self) -> String {
        self.bytes.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_quoted_windows_batch_invocation() {
        let command = windows_batch_command(
            std::path::Path::new(r"C:\Program Files & Tools\codex.cmd"),
            &["app-server".to_string(), "--stdio".to_string()],
        );
        assert_eq!(
            command,
            r#"/D /S /C ""C:\Program Files & Tools\codex.cmd" app-server --stdio""#
        );
    }

    #[test]
    fn quotes_windows_args_only_when_needed() {
        assert_eq!(windows_quote_arg("plain", false), "plain");
        assert_eq!(windows_quote_arg("two words", false), "\"two words\"");
        assert_eq!(windows_quote_arg("", false), "\"\"");
    }
}
