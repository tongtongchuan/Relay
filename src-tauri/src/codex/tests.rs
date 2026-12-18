use super::*;
use std::{fs, path::Path};
use tokio::sync::mpsc;

fn response() -> Value {
    json!({
        "id": 1,
        "result": {
            "userAgent": "relay/1.2.3 (private details)",
            "codexHome": std::env::current_dir().unwrap(),
            "platformOs": "linux",
            "platformFamily": "unix",
        }
    })
}

#[test]
fn every_connection_error_has_a_message_in_both_languages() {
    let reasons = schemars::schema_for!(ConnectionError)
        .schema
        .enum_values
        .unwrap();
    check_translations(
        include_str!("../../../src/connection-errors.json"),
        "",
        reasons,
    );
}

#[test]
fn saved_and_historical_outcomes_match_the_desktop_labels() {
    let outcomes = schemars::schema_for!(Outcome).schema.enum_values.unwrap();
    check_translations(include_str!("../../../src/outcomes.json"), "", outcomes);
}

#[test]
fn activities_match_the_desktop_progress_labels() {
    let activities = schemars::schema_for!(Activity).schema.enum_values.unwrap();
    check_translations(
        include_str!("../../../src/messages.json"),
        "/chat/activity",
        activities,
    );
}

#[test]
fn approval_headings_match_the_prompt_kinds() {
    let kinds = schemars::schema_for!(session::PromptKind)
        .schema
        .enum_values
        .unwrap();
    check_translations(
        include_str!("../../../src/messages.json"),
        "/approvals/headings",
        kinds,
    );
}

#[test]
fn forwarded_codex_policies_have_labels_in_both_languages() {
    // Keep upstream codes open on the wire so an unfamiliar policy can still be shown.
    // on-failure is retained for compatibility with older configurations.
    let messages = include_str!("../../../src/messages.json");
    let sandboxes = [
        "readOnly",
        "workspaceWrite",
        "dangerFullAccess",
        "externalSandbox",
    ];
    let policies = ["untrusted", "on-request", "on-failure", "never", "granular"];
    check_translations(
        messages,
        "/policy/sandbox",
        sandboxes.map(Value::from).into(),
    );
    check_translations(
        messages,
        "/policy/approval",
        policies.map(Value::from).into(),
    );
}

#[test]
fn only_an_active_thread_reports_progress_and_only_a_finished_turn_has_an_outcome() {
    for kind in ["notLoaded", "idle", "unknown"] {
        assert_eq!(Activity::from_status(&json!({"type":kind})), None);
    }
    let waiting = json!({"type":"active","activeFlags":["waitingOnApproval"]});
    assert_eq!(json!(Activity::from_status(&waiting)), "approval");
    assert_eq!(
        json!(Activity::from_status(&json!({"type":"active"}))),
        "generating"
    );
    assert_eq!(turn_outcome("inProgress"), None);
    assert_eq!(turn_outcome("unknown"), None);
}

#[test]
fn every_session_and_profile_error_has_a_message_in_both_languages() {
    use crate::profile::Problem;
    let mut reasons = schemars::schema_for!(Failure).schema.enum_values.unwrap();
    reasons.extend(schemars::schema_for!(Problem).schema.enum_values.unwrap());
    check_translations(include_str!("../../../src/problems.json"), "", reasons);
    assert_eq!(
        json!(Event::Failed {
            reason: Failure::Profile(Problem::MissingWorkspace)
        }),
        json!({"type":"failed", "reason":"missingWorkspace"})
    );
}

fn check_translations(source: &str, section: &str, reasons: Vec<Value>) {
    let messages: Value = serde_json::from_str(source).unwrap();
    for language in ["en", "zh"] {
        let translations = messages[language]
            .pointer(section)
            .unwrap()
            .as_object()
            .unwrap();
        for reason in &reasons {
            let key = reason.as_str().unwrap();
            assert!(
                translations
                    .get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.trim().is_empty()),
                "Missing {language} translation for {key}"
            );
        }
        assert_eq!(
            translations.len(),
            reasons.len(),
            "Stale {language} translations"
        );
    }
}

#[test]
fn platform_comparison_and_display_use_the_same_name() {
    for (wire, name) in [
        ("linux", "Linux"),
        (" MACOS ", "macOS"),
        ("wInDoWs", "Windows"),
        (" Future-OS ", "Future-OS"),
    ] {
        let platform = serde_json::from_value::<Platform>(json!(wire)).unwrap();
        assert_eq!(json!(platform), name);
        assert_eq!(
            platform,
            serde_json::from_value::<Platform>(json!(name)).unwrap()
        );
    }
    assert!(serde_json::from_value::<Platform>(json!(" \t ")).is_err());
}

#[tokio::test]
async fn handshake_correlates_response_and_acknowledges_only_once() {
    let mut reply = response();
    reply["result"]["platformOs"] = json!("Future-OS");
    let incoming = format!(
        "{}\n{}\n{reply}\r\n",
        json!({"method": "configWarning", "params": {}}),
        json!({"id": 2, "result": {}}),
    );
    let mut sent = Vec::new();
    let ready = handshake(&mut sent, &mut BufReader::new(incoming.as_bytes()))
        .await
        .unwrap();
    let frames: Vec<Value> = String::from_utf8(sent)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0]["method"], "initialize");
    assert_eq!(frames[0]["id"], 1);
    assert_eq!(frames[0]["params"]["clientInfo"]["name"], "relay");
    assert_eq!(frames[1], json!({"method": "initialized"}));
    assert_eq!(
        json!(ready),
        json!({"state":"ready","version":"1.2.3","platform":"Future-OS"})
    );
}

#[tokio::test]
async fn rejected_or_incomplete_handshake_never_announces_readiness() {
    let mut relative = response();
    relative["result"]["codexHome"] = json!("relative");
    let mut invalid_platform = response();
    invalid_platform["result"]["platformOs"] = json!("  ");
    for frame in [
        format!("{relative}\n"),
        format!("{invalid_platform}\n"),
        format!(
            "{}\n",
            json!({"id":1, "error":{"code":-32600, "message":"private"}})
        ),
        format!("{}\n", json!({"id":1, "result":{}})),
        response().to_string(), // EOF before the newline
        "x".repeat(1024 * 1024),
    ] {
        let mut sent = Vec::new();
        let error = handshake(&mut sent, &mut BufReader::new(frame.as_bytes()))
            .await
            .unwrap_err();
        assert_eq!(error, ConnectionError::Protocol);
        assert_eq!(sent.iter().filter(|&&b| b == b'\n').count(), 1);
    }
}

#[tokio::test]
async fn missing_resource_does_not_fall_back_to_path() {
    let paths = LaunchPaths {
        executable: std::env::current_exe().unwrap(),
        package: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/absent"),
        home: std::env::temp_dir().join("relay-unused-home"),
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let codex = Codex::default();
    codex
        .connect(paths, move |status| tx.send(status).unwrap())
        .await;
    let status = timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(json!(status), json!({"state":"failed", "reason":"missing"}));
    codex.shutdown().await;
    assert!(rx.recv().await.is_none());
}

#[tokio::test]
#[ignore = "requires pnpm codex:prepare"]
async fn bundled_codex_reconnects_and_shuts_down() {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR"));
    let home = resources
        .join("target")
        .join(format!("codex-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&home).unwrap();
    let codex = Codex::default();
    let mut previous: Option<mpsc::UnboundedReceiver<Status>> = None;
    for _ in 0..2 {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let paths = LaunchPaths {
            executable: std::env::current_exe().unwrap(),
            package: resources.join("resources/codex"),
            home: home.clone(),
        };
        codex
            .connect(paths, move |status| tx.send(status).unwrap())
            .await;
        if let Some(mut old) = previous.take() {
            assert!(old.recv().await.is_none());
        }
        match timeout(Duration::from_secs(15), rx.recv())
            .await
            .unwrap()
            .unwrap()
        {
            Status::Ready { version, platform } => {
                let pin: Value =
                    serde_json::from_str(include_str!("../../../scripts/codex-release.json"))
                        .unwrap();
                assert_eq!(version, pin["version"]);
                let host: Platform = serde_json::from_value(json!(std::env::consts::OS)).unwrap();
                assert_eq!(platform, host);
            }
            other => panic!("unexpected connection status {other:?}"),
        }
        previous = Some(rx);
    }
    codex.shutdown().await;
    assert!(previous.unwrap().recv().await.is_none());
    fs::remove_dir_all(home).unwrap();
}
