#![cfg(unix)]

use std::env;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use relay_lib::codex::{ProcessCodexEngine, resolver};
use relay_lib::core::model::CodexProbeStatus;

// A tiny CLI fixture. The fake interpreters delegate the script body to sh.
const CLI: &str = r#"
case "$1" in
  --version) echo 'codex-cli 0.179.0' ;;
  login) echo 'Not logged in'; exit 1 ;;
  app-server)
    IFS= read -r request || exit 1
    id=${request#*\"id\":}
    id=${id%%[!0-9]*}
    : > initialized
    printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"
    while IFS= read -r line; do :; done ;;
  *) exit 2 ;;
esac
"#;

fn script(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[derive(Clone, Copy)]
enum Fixture {
    Shim(&'static str),
    LoginShell,
    BareCommand,
}

// Re-exec just this test so neither PATH nor the working directory is changed
// in the shared test runner. No system directory is on the fixture's PATH.
fn run(test: &str, fixture: Fixture) {
    if let Some(root) = env::var_os("RELAY_LAUNCH_FIXTURE") {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(check_launch(PathBuf::from(root), fixture));
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let desktop = root.join("desktop");
    let project = root.join("projects/example");
    let bin = root.join("bin");
    let tools = desktop.join("tools");
    for dir in [&tools, &project, &bin] {
        fs::create_dir_all(dir).unwrap();
    }
    let shell = root.join("login-shell");
    script(&shell, "#!/bin/sh\nprintf %s ../bin\n");
    let node = "#!/bin/sh\nexec /bin/sh \"$@\"\n";
    let relative_node = matches!(fixture, Fixture::Shim("node"));
    if let Fixture::Shim(name) = fixture {
        script(&bin.join("codex"), &format!("#!/usr/bin/env {name}\n{CLI}"));
        script(&bin.join("node"), node);
        if relative_node {
            script(&tools.join("node"), node);
        }
        if name == "node-custom" {
            script(
                &tools.join(name),
                "#!/bin/sh\n[ \"$PATH\" = \"$EXPECTED_PATH\" ] || exit 1\nexec /bin/sh \"$@\"\n",
            );
        }
    } else if matches!(fixture, Fixture::BareCommand) {
        script(&tools.join("codex"), &format!("#!/bin/sh\n{CLI}"));
    } else {
        script(&root.join("cli"), &format!("#!/bin/sh\n{CLI}"));
        symlink("../cli", bin.join("codex")).unwrap();
    }
    let path = if relative_node {
        Path::new("tools")
    } else {
        &tools
    };
    let status = Command::new(env::current_exe().unwrap())
        .args(["--exact", test])
        .current_dir(&desktop)
        .env_clear()
        .env("RELAY_LAUNCH_FIXTURE", &root)
        // Keep the fixture out of the resolver's standard $HOME/bin fallback.
        .env("HOME", &desktop)
        .env("SHELL", shell)
        .env("PATH", path)
        .env("EXPECTED_PATH", path)
        .status()
        .unwrap();
    assert!(status.success(), "{test} failed in the isolated process");
    assert!(desktop.join("initialized").is_file());
    assert!(project.join("initialized").is_file());
}

async fn check_launch(root: PathBuf, fixture: Fixture) {
    let cli = root.join("bin/codex");
    let engine = ProcessCodexEngine::new();
    if matches!(fixture, Fixture::BareCommand) {
        let probe = resolver::probe_executable(Path::new("codex")).await;
        assert_eq!(probe.status, CodexProbeStatus::Ready, "{probe:?}");
    } else if matches!(fixture, Fixture::Shim(_)) {
        engine.set_custom_path(Some(cli.to_str().unwrap().to_owned()));
    } else {
        // A failed login PATH lookup must not run a real system installation.
        let resolved = resolver::resolve_executable(None).await.unwrap();
        assert!(resolved.is_absolute());
        assert!(resolved.is_symlink());
        assert_eq!(
            resolved.canonicalize().unwrap(),
            cli.canonicalize().unwrap()
        );
    }
    let probe = engine.probe().await;
    assert_eq!(probe.status, CodexProbeStatus::Ready, "{probe:?}");
    assert_eq!(probe.login_status.as_deref(), Some("Not logged in"));
    let server = engine
        .spawn_initialized(Some(root.join("projects/example")))
        .await
        .expect("a ready CLI should also start in the project directory");
    server.close().await;
}

#[test]
fn relative_node_at_probe_keeps_a_sibling_fallback() {
    run(
        "relative_node_at_probe_keeps_a_sibling_fallback",
        Fixture::Shim("node"),
    );
}

#[test]
fn login_shell_relative_bin_is_anchored_before_launch() {
    run(
        "login_shell_relative_bin_is_anchored_before_launch",
        Fixture::LoginShell,
    );
}

#[test]
fn other_interpreters_keep_the_inherited_path() {
    run(
        "other_interpreters_keep_the_inherited_path",
        Fixture::Shim("node-custom"),
    );
}

#[test]
fn node_shebang_accepts_two_spaces() {
    run("node_shebang_accepts_two_spaces", Fixture::Shim(" node"));
}

#[test]
fn bare_command_probe_uses_inherited_path() {
    run(
        "bare_command_probe_uses_inherited_path",
        Fixture::BareCommand,
    );
}
