use super::*;
use std::fs;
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

#[tokio::test]
async fn handshake_correlates_response_and_acknowledges_only_once() {
    let incoming = format!(
        "{}\n{}\n{}\r\n",
        json!({"method": "configWarning", "params": {}}),
        json!({"id": 2, "result": {}}),
        response()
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
        json!({"state":"ready","version":"1.2.3","platform":"linux"})
    );
}

#[tokio::test]
async fn rejected_or_incomplete_handshake_never_announces_readiness() {
    let mut relative = response();
    relative["result"]["codexHome"] = json!("relative");
    for frame in [
        format!("{relative}\n"),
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
        assert_eq!(error, Problem::Protocol);
        assert_eq!(sent.iter().filter(|&&b| b == b'\n').count(), 1);
    }
}

#[tokio::test]
async fn missing_resource_does_not_fall_back_to_path() {
    let absent = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/absent");
    let error = Codex::default()
        .connect(&absent, &absent, |_| unreachable!())
        .await;
    assert_eq!(error, Err(Problem::Missing));
}

#[tokio::test]
#[ignore = "requires pnpm codex:prepare"]
async fn bundled_codex_reconnects_and_shuts_down() {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR"));
    let home = resources
        .join("target")
        .join(format!("codex-test-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let codex = Codex::default();
    let mut previous: Option<mpsc::UnboundedReceiver<Status>> = None;
    for _ in 0..2 {
        let (tx, mut rx) = mpsc::unbounded_channel();
        codex
            .connect(&resources.join("resources/codex"), &home, move |message| {
                tx.send(message).unwrap()
            })
            .await
            .unwrap();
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
                assert_eq!(platform, std::env::consts::OS);
            }
            other => panic!("unexpected connection status {other:?}"),
        }
        previous = Some(rx);
    }
    codex.shutdown().await;
    assert!(previous.unwrap().recv().await.is_none());
    fs::remove_dir_all(home).unwrap();
}
