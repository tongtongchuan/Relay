use super::*;
use crate::profile::Provider;
use tokio::io::{duplex, split};
use tokio::time::{advance, timeout};
use uuid::Uuid;

fn submission() -> (Submission, mpsc::UnboundedReceiver<Event>) {
    let cwd = dunce::canonicalize(".").unwrap();
    let target = Target {
        cwd: cwd.clone(),
        auth_dir: cwd.join("profile"),
        provider: Provider {
            id: Uuid::new_v4(),
            name: "Test".into(),
            base_url: "https://example.org/v1".into(),
            models: vec!["model".into()],
        },
        model: "model".into(),
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let request = Submission::new(target, None, "private message".into(), move |event| {
        tx.send(event).unwrap();
    });
    (request, rx)
}

fn thread_response(sent: &Value) -> Value {
    assert_eq!(sent["method"], "thread/start");
    assert!(!sent.to_string().contains("private message"));
    let params = &sent["params"];
    let cwd = &params["cwd"];
    json!({
        "id":sent["id"],
        "result":{
            "cwd":cwd, "model":params["model"], "modelProvider":params["modelProvider"],
            "thread":{"cwd":cwd, "model":params["model"], "modelProvider":params["modelProvider"], "id":"thread"}
        }
    })
}

fn begin() -> (Session, Value, mpsc::UnboundedReceiver<Event>) {
    let mut session = Session::default();
    let (request, rx) = submission();
    let sent = session.submit(request, Path::new("relay")).unwrap();
    (session, thread_response(&sent), rx)
}

#[test]
fn mismatched_thread_or_effective_settings_prevent_turn_start() {
    for field in ["cwd", "modelProvider", "model"] {
        for source in ["/result", "/result/thread"] {
            let (mut session, mut result, mut rx) = begin();
            result.pointer_mut(source).unwrap()[field] = match field {
                "cwd" => json!(dunce::canonicalize("..").unwrap()),
                _ => json!("wrong"),
            };
            assert!(session.receive(result).is_none());
            assert!(matches!(
                rx.try_recv(),
                Ok(Event::Failed {
                    reason: Failure::WrongTarget
                })
            ));
            assert!(rx.is_closed());
        }
    }
}

#[test]
fn sends_only_after_validation_and_correlates_early_notifications() {
    let (mut session, result, mut rx) = begin();
    let send = session.receive(result).unwrap();
    assert_eq!(send["method"], "turn/start");
    assert_eq!(send["params"]["input"][0]["text"], "private message");
    assert_eq!(
        json!(rx.try_recv().unwrap()),
        json!({"type":"started","threadId":"thread"})
    );
    for (thread, turn) in [
        ("other", "current"),
        ("thread", "previous"),
        ("thread", "current"),
    ] {
        session.receive(json!({"method":"item/agentMessage/delta","params":{
            "threadId":thread,"turnId":turn,"itemId":"a","delta":turn
        }}));
    }
    assert!(rx.try_recv().is_err());
    session.receive(json!({"id":send["id"],"result":{"turn":{"id":"current"}}}));
    assert_eq!(
        json!(rx.try_recv().unwrap()),
        json!({"type":"delta","itemId":"a","delta":"current"})
    );
    session.receive(json!({"method":"turn/completed","params":{
        "threadId":"thread", "turn":{"id":"current","status":"completed"}
    }}));
    assert!(matches!(rx.try_recv(), Ok(Event::Completed)));
    assert!(rx.is_closed());
}

#[test]
fn a_permission_request_cannot_silently_grant_access() {
    let (mut session, result, mut rx) = begin();
    let send = session.receive(result).unwrap();
    session.receive(json!({"id":send["id"],"result":{"turn":{"id":"current"}}}));
    let request = json!({"id":"permission","method":"item/commandExecution/requestApproval",
        "params":{"threadId":"thread","turnId":"current"}});
    assert_eq!(
        session.receive(request).unwrap(),
        json!({"id":"permission","result":{"decision":"decline"}})
    );
    session.receive(json!({"method":"turn/completed","params":{
        "threadId":"thread", "turn":{"id":"current","status":"completed"}
    }}));
    assert!(matches!(rx.try_recv(), Ok(Event::Started { .. })));
    assert_eq!(
        json!(rx.try_recv().unwrap()),
        json!({"type":"failed","reason":"approvalRequired"})
    );
}

#[tokio::test(start_paused = true)]
async fn serve_preserves_partial_frames_across_ticks_and_expires_unanswered_requests() {
    let (relay, peer) = duplex(4096);
    let (read, mut write) = split(relay);
    let (replies, mut input) = split(peer);
    let mut lines = BufReader::new(replies).lines();
    let (tx, rx) = mpsc::channel(2);
    let task = tokio::spawn(async move {
        timeout(
            REQUEST_TIMEOUT * 2,
            serve(
                &mut write,
                &mut BufReader::new(read),
                rx,
                Path::new("relay"),
            ),
        )
        .await
        .expect("session loop stalled")
    });
    let (open, opening) = submission();
    let (turn, mut starting) = submission();
    tx.send(open).await.unwrap();
    tx.send(turn).await.unwrap();
    let mut next = async || {
        let line = lines.next_line().await.unwrap().unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    let first = next().await;
    let second = next().await;
    assert_eq!(first["id"], INITIALIZE_ID + 1);
    assert_eq!(second["id"], INITIALIZE_ID + 2);

    // Leave the first thread unanswered. Interrupt the second response with
    // a timer tick and a late initialization response on the same pipe.
    let response = format!("{}\r\n", thread_response(&second));
    let (prefix, rest) = response.split_at(5);
    input
        .write_all(format!("{{\"id\":{INITIALIZE_ID}}}\n{prefix}").as_bytes())
        .await
        .unwrap();
    tokio::task::yield_now().await;
    advance(Duration::from_secs(2)).await;
    tokio::task::yield_now().await;
    input.write_all(rest.as_bytes()).await.unwrap();
    let start = next().await;
    assert_eq!(start["method"], "turn/start");
    assert_eq!(start["id"], INITIALIZE_ID + 3);
    assert!(matches!(starting.recv().await, Some(Event::Started { .. })));
    advance(REQUEST_TIMEOUT).await;
    for mut events in [opening, starting] {
        assert!(matches!(
            events.recv().await,
            Some(Event::Failed {
                reason: Failure::Timeout
            })
        ));
        assert!(events.recv().await.is_none());
    }
    drop(tx);
    assert_eq!(task.await.unwrap(), Ok(()));
}

#[tokio::test]
async fn serve_rejects_invalid_truncated_and_oversize_frames() {
    async fn read(bytes: &[u8]) -> ConnectionError {
        let (_tx, rx) = mpsc::channel(1);
        serve(
            &mut tokio::io::sink(),
            &mut BufReader::new(bytes),
            rx,
            Path::new("relay"),
        )
        .await
        .unwrap_err()
    }
    for bytes in [b"bad\n".as_slice(), b"{}"] {
        assert_eq!(read(bytes).await, ConnectionError::Protocol);
    }
    let mut frame = vec![b' '; MAX_FRAME_BYTES - 3];
    frame.extend_from_slice(b"{}\n");
    assert_eq!(read(&frame).await, ConnectionError::Disconnected);
    frame.insert(0, b' ');
    assert_eq!(read(&frame).await, ConnectionError::Protocol);
}
