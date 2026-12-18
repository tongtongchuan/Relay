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
            text_only_models: vec![],
            models: vec!["model".into()],
        },
        model: "model".into(),
    };
    let (tx, rx) = mpsc::unbounded_channel();
    let request = Submission::new(
        target,
        1,
        None,
        "private message".into(),
        vec![],
        move |event| {
            let _ = tx.send(event);
        },
    );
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
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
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
    assert!(matches!(rx.try_recv(), Ok(Event::Started { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    let request = json!({"id":"permission","method":"item/commandExecution/requestApproval",
        "params":{"threadId":"thread","turnId":"current"}});
    assert_eq!(
        session.receive(request).unwrap(),
        json!({"id":"permission","result":{"decision":"decline"}})
    );
    session.receive(json!({"method":"turn/completed","params":{
        "threadId":"thread", "turn":{"id":"current","status":"completed"}
    }}));
    assert!(matches!(rx.try_recv(), Ok(Event::Unsupported)));
    assert_eq!(
        json!(rx.try_recv().unwrap()),
        json!({"type":"failed","reason":"noReply"})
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
                || {},
            ),
        )
        .await
        .expect("session loop stalled")
    });
    let (open, opening) = submission();
    let (mut turn, mut starting) = submission();
    turn.attempt = 2;
    tx.send(Command::Send(Box::new(open))).await.unwrap();
    tx.send(Command::Send(Box::new(turn))).await.unwrap();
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
            || {},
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

#[test]
fn completed_items_replace_previews_and_ignore_duplicate_finals_and_late_deltas() {
    let (mut session, result, mut rx) = begin();
    let request = session.receive(result).unwrap();
    let delta = json!({"method":"item/agentMessage/delta","params":{
        "threadId":"thread","turnId":"turn","itemId":"a","delta":"pre"
    }});
    let item = json!({"type":"agentMessage","id":"a","text":"corrected"});
    let final_item = json!({"method":"item/completed","params":{
        "threadId":"thread","turnId":"turn","item":item
    }});
    session.receive(delta.clone());
    session.receive(final_item.clone());
    let ack = json!({"id":request["id"],"result":{"turn":{"id":"turn"}}});
    session.receive(ack.clone());
    session.receive(ack);
    session.receive(delta);
    session.receive(final_item);
    let end = json!({"method":"turn/completed","params":{
        "threadId":"thread","turn":{"id":"turn","status":"completed","items":[item,
        {"type":"agentMessage","id":"b","text":"final only"}]}
    }});
    session.receive(end.clone());
    session.receive(end);
    assert!(matches!(rx.try_recv(), Ok(Event::Started { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    assert!(matches!(rx.try_recv(),Ok(Event::Delta{delta,..}) if delta=="pre"));
    assert!(matches!(rx.try_recv(),Ok(Event::Message{text,..}) if text=="corrected"));
    assert!(matches!(rx.try_recv(),Ok(Event::Message{text,..}) if text=="final only"));
    assert!(matches!(rx.try_recv(), Ok(Event::Completed)));
    assert!(rx.is_closed() && rx.is_empty());
}

fn unused_start(result: &mut Value) {
    let thread = &mut result["result"]["thread"];
    thread["sessionId"] = thread["id"].clone();
    thread["preview"] = json!("");
    thread["status"] = json!({"type":"idle"});
    thread["turns"] = json!([]);
    thread["path"] = json!(std::env::temp_dir().join(Uuid::new_v4().to_string()));
}

#[test]
fn stop_before_open_ends_immediately_and_releases_only_that_empty_thread_once() {
    let (mut session, mut result, mut rx) = begin();
    unused_start(&mut result);
    assert!(session.stop(1).is_none());
    assert!(matches!(rx.try_recv(), Ok(Event::Stopped)));
    assert!(rx.is_closed());
    let cleanup = session.receive(result.clone()).unwrap();
    assert_eq!(cleanup["method"], "thread/delete");
    assert_eq!(cleanup["params"], json!({"threadId":"thread"}));
    assert_ne!(cleanup["id"], result["id"]);
    assert!(session.receive(result).is_none());
    assert!(
        session
            .receive(json!({"id":cleanup["id"],"result":{}}))
            .is_none()
    );
    assert!(rx.is_closed() && rx.is_empty());
}

#[test]
fn cancellation_does_not_discard_existing_or_unverified_threads() {
    for (field, value) in [
        ("sessionId", json!("other")),
        ("preview", json!("earlier question")),
        ("turns", json!([{"id":"existing"}])),
        ("path", json!(std::env::current_exe().unwrap())),
        ("path", Value::Null),
        ("status", json!({"type":"active"})),
        ("modelProvider", json!("other")),
        ("parentThreadId", json!("parent")),
    ] {
        let (mut session, mut result, mut rx) = begin();
        unused_start(&mut result);
        result["result"]["thread"][field] = value;
        session.stop(1);
        assert!(session.receive(result).is_none(), "{field}");
        assert!(matches!(rx.try_recv(), Ok(Event::Stopped)));
    }

    let mut session = Session::default();
    let (mut request, mut rx) = submission();
    request.thread = Some("existing".into());
    let read = session.submit(request, Path::new("relay")).unwrap();
    session.stop(1);
    assert!(
        session
            .receive(json!({"id":read["id"], "result":{"thread":{"id":"existing"}}}))
            .is_none()
    );
    assert!(matches!(rx.try_recv(), Ok(Event::Stopped)));
}

#[tokio::test(start_paused = true)]
async fn cancelled_start_cleanup_expires_and_never_targets_a_known_thread() {
    let (mut session, mut result, _rx) = begin();
    unused_start(&mut result);
    session.stop(1);
    advance(REQUEST_TIMEOUT).await;
    session.expire();
    assert!(session.receive(result).is_none());

    let (mut session, mut result, _rx) = begin();
    unused_start(&mut result);
    session.stop(1);
    let (second, _events) = submission();
    let retry = session.submit(second, Path::new("relay")).unwrap();
    let turn = session.receive(thread_response(&retry)).unwrap();
    assert_eq!(turn["method"], "turn/start");
    assert!(session.receive(result).is_none());
}

#[tokio::test(start_paused = true)]
async fn stopping_before_ack_uses_the_confirmed_turn_and_can_retry_an_interrupt_failure() {
    let (mut session, result, mut rx) = begin();
    let request = session.receive(result).unwrap();
    assert!(session.stop(1).is_none());
    let stop = session
        .receive(json!({"id":request["id"],"result":{"turn":{"id":"turn"}}}))
        .unwrap();
    assert_eq!(stop["method"], "turn/interrupt");
    assert_eq!(stop["params"], json!({"threadId":"thread","turnId":"turn"}));
    assert!(session.stop(1).is_none());
    session.receive(json!({"id":stop["id"],"error":{"code":-32600}}));
    assert!(matches!(rx.try_recv(), Ok(Event::Started { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::StopFailed)));
    let second = session.stop(1).unwrap();
    assert_ne!(second["id"], stop["id"]);
    advance(REQUEST_TIMEOUT - Duration::from_secs(1)).await;
    session.receive(json!({"id":second["id"],"result":{}}));
    // Crossing the original request deadline must not report StopFailed.
    advance(Duration::from_secs(2)).await;
    session.expire();
    assert!(session.stop(1).is_none());
    assert!(rx.is_empty());
    session.receive(json!({"method":"turn/completed","params":{
        "threadId":"thread","turn":{"id":"turn","status":"interrupted"}
    }}));
    assert!(matches!(rx.try_recv(), Ok(Event::Stopped)));
    assert!(rx.is_closed() && rx.is_empty());
}

#[tokio::test(start_paused = true)]
async fn accepted_stop_without_completion_releases_the_turn_for_history_recovery() {
    let (mut session, result, mut rx) = begin();
    let start = session.receive(result).unwrap();
    session.receive(json!({"id":start["id"],"result":{"turn":{"id":"late"}}}));
    let stop = session.stop(1).unwrap();
    session.receive(json!({"id":stop["id"],"result":{}}));
    advance(INTERRUPT_COMPLETION_GRACE).await;
    session.expire();
    assert!(matches!(rx.try_recv(), Ok(Event::Started { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::CheckHistory)));
    assert!(rx.is_closed() && rx.is_empty());

    let (mut next, _events) = submission();
    next.attempt = 2;
    next.thread = Some("thread".into());
    let read = session.submit(next, Path::new("relay")).unwrap();
    assert_eq!(read["method"], "thread/read");
    session.receive(json!({"method":"turn/completed","params":{
        "threadId":"thread","turn":{"id":"late","status":"interrupted"}
    }}));
    assert!(rx.is_empty());
}

#[tokio::test(start_paused = true)]
async fn only_an_unanswered_interrupt_times_out_and_rearms_stop() {
    let (mut session, result, mut rx) = begin();
    let start = session.receive(result).unwrap();
    session.receive(json!({"id":start["id"],"result":{"turn":{"id":"current"}}}));
    let first = session.stop(1).unwrap();
    advance(REQUEST_TIMEOUT).await;
    session.expire();
    assert!(matches!(rx.try_recv(), Ok(Event::Started { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    assert!(matches!(rx.try_recv(), Ok(Event::StopFailed)));
    let second = session.stop(1).unwrap();
    assert_ne!(first["id"], second["id"]);
    session.receive(json!({"id":first["id"],"result":{}}));
    advance(REQUEST_TIMEOUT).await;
    session.expire();
    assert!(matches!(rx.try_recv(), Ok(Event::StopFailed)));
    assert!(rx.is_empty());
}

#[test]
fn a_cold_resume_checks_the_saved_destination_before_sending_overrides() {
    let mut session = Session::default();
    let (mut request, mut rx) = submission();
    request.thread = Some("original".into());
    let read = session.submit(request, Path::new("relay")).unwrap();
    assert_eq!(read["method"], "thread/read");
    assert_eq!(read["params"], json!({"threadId":"original"}));
    let response = json!({"id":read["id"],"result":{"thread":{
        "id":"original","cwd":dunce::canonicalize(".").unwrap(),"modelProvider":"other"
    }}});
    assert!(session.receive(response).is_none());
    assert!(matches!(
        rx.try_recv(),
        Ok(Event::Failed {
            reason: Failure::WrongTarget
        })
    ));
}

#[test]
fn only_a_verified_live_model_can_differ_from_the_requested_model_on_resume() {
    for (status, returned_model, accepted) in [
        ("idle", "previous", true),
        ("idle", "unrelated", false),
        ("notLoaded", "previous", false),
        ("notLoaded", "model", true),
    ] {
        let mut session = Session::default();
        let (mut request, mut rx) = submission();
        request.thread = Some("thread".into());
        let cwd = request.target.cwd.clone();
        let provider = request.target.provider.codex_id();
        let read = session.submit(request, Path::new("relay")).unwrap();
        let saved = json!({
            "id":"thread", "cwd":cwd, "modelProvider":provider, "model":"previous",
            "status":{"type":status}
        });
        let resume = session
            .receive(json!({
                "id":read["id"], "result":{"thread":saved}
            }))
            .unwrap();
        assert_eq!(resume["method"], "thread/resume");
        assert_eq!(resume["params"]["threadId"], "thread");
        assert!(rx.is_empty());
        let result = json!({
            "cwd":cwd, "modelProvider":provider, "model":returned_model,
            "thread":{"id":"thread","cwd":cwd,"modelProvider":provider,"model":returned_model}
        });
        let turn = session.receive(json!({"id":resume["id"], "result":result}));
        if accepted {
            let frame = turn.unwrap();
            assert_eq!(frame["method"], "turn/start");
            assert_eq!(frame["params"]["model"], "model");
        } else {
            assert!(turn.is_none());
            assert!(matches!(
                rx.try_recv(),
                Ok(Event::Failed {
                    reason: Failure::WrongTarget
                })
            ));
        }
    }
}

fn active() -> (Session, mpsc::UnboundedReceiver<Event>) {
    let (mut session, mut result, mut rx) = begin();
    result["result"]["sandbox"] = json!({"type":"workspaceWrite","writableRoots":["/demo"]});
    result["result"]["approvalPolicy"] = json!("on-request");
    let start = session.receive(result).unwrap();
    let event = json!(rx.try_recv().unwrap());
    assert_eq!(event["policy"]["sandbox"]["type"], "workspaceWrite");
    assert_eq!(event["policy"]["approvalPolicy"], "on-request");
    session.receive(json!({"id":start["id"],"result":{"turn":{"id":"current"}}}));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    (session, rx)
}

fn command_prompt() -> Value {
    json!({"id":0, "method":"item/commandExecution/requestApproval", "params":{
        "threadId":"thread","turnId":"current","itemId":"command",
        "command":"printf test","cwd":"/demo","reason":"Print a word",
        "availableDecisions":["accept","decline"]
    }})
}

fn answer(session: &mut Session, attempt: u64, prompt: &Value, allow: bool) -> Option<Value> {
    let (reply, mut rx) = oneshot::channel();
    let decision = Command::Decide {
        attempt,
        token: serde_json::from_value(prompt["token"].clone()).unwrap(),
        allow,
        reply,
    };
    let frame = session.command(decision, Path::new("relay"));
    assert_eq!(
        rx.try_recv().unwrap(),
        frame.as_ref().map(|_| ()).ok_or(Failure::ExpiredApproval)
    );
    frame
}

#[test]
fn decisions_use_the_original_callback_id_exactly_once_even_when_an_item_is_reused() {
    let (mut session, mut events) = active();
    let request = command_prompt();
    let mut second = request.clone();
    second["id"] = json!("second");
    second["params"]["approvalId"] = json!("subcommand");
    for req in [request.clone(), request.clone(), second] {
        assert!(session.receive(req).is_none());
    }
    let first = json!(events.try_recv().unwrap())["prompt"].clone();
    let other = json!(events.try_recv().unwrap())["prompt"].clone();
    assert_eq!(first["details"], "printf test");
    assert_eq!(first["cwd"], "/demo");
    assert_ne!(first["token"], other["token"]);
    assert!(events.is_empty());
    assert_eq!(answer(&mut session, 2, &first, true), None);
    assert_eq!(
        answer(&mut session, 1, &other, false),
        Some(json!({"id":"second","result":{"decision":"decline"}}))
    );
    assert_eq!(
        answer(&mut session, 1, &first, true),
        Some(json!({"id":0,"result":{"decision":"accept"}}))
    );
    assert_eq!(answer(&mut session, 1, &first, true), None);
    assert_eq!(session.receive(request), None);
    for request in [other, first] {
        assert_eq!(
            json!(events.try_recv().unwrap()),
            json!({"type":"resolved","token":request["token"]})
        );
    }
    assert!(events.is_empty());
}

#[test]
fn resolution_stop_completed_item_and_process_replacement_revoke_approval() {
    for end in ["server", "stop", "item", "turn", "disconnect"] {
        let (mut session, mut events) = active();
        session.receive(command_prompt());
        let prompt = json!(events.try_recv().unwrap())["prompt"].clone();
        match end {
            "server" => {
                session.receive(json!({"method":"serverRequest/resolved","params":{"threadId":"thread","requestId":0}}));
            }
            "stop" => {
                session.stop(1);
            }
            "item" => {
                session.receive(json!({"method":"item/completed","params":{"threadId":"thread","turnId":"current","item":{"type":"commandExecution","id":"command"}}}));
            }
            "turn" => {
                session.receive(json!({"method":"turn/completed","params":{"threadId":"thread","turn":{"id":"current","status":"interrupted"}}}));
            }
            _ => {
                (session, _) = active();
                session.receive(command_prompt());
            }
        }
        assert_eq!(answer(&mut session, 1, &prompt, true), None);
        if matches!(end, "server" | "stop" | "item") {
            assert_eq!(json!(events.try_recv().unwrap())["token"], prompt["token"]);
        }
    }
}

#[test]
fn resolved_callbacks_and_incomplete_grants_cannot_open_a_prompt() {
    let (mut session, mut events) = active();
    session.receive(
        json!({"method":"serverRequest/resolved","params":{"threadId":"thread","requestId":0}}),
    );
    assert_eq!(session.receive(command_prompt()), None);
    assert!(events.is_empty());

    let response = session.receive(
        json!({"id":1,"method":"item/permissions/requestApproval","params":{
            "threadId":"thread","turnId":"current","itemId":"access",
            "permissions":{"fileSystem":{"write":["relative/path"]}}
        }}),
    );
    assert_eq!(
        response.unwrap()["result"],
        json!({"permissions":{},"scope":"turn"})
    );
    assert!(matches!(events.try_recv(), Ok(Event::Unsupported)));
}

#[test]
fn file_prompts_include_the_exact_diff_and_extra_grants_are_limited_to_one_turn() {
    let (mut session, mut events) = active();
    session.receive(
        json!({"method":"item/started","params":{"threadId":"thread","turnId":"current",
        "item":{"id":"patch","type":"fileChange","changes":[
            {"path":"/demo/note","kind":{"type":"update"},"diff":"-old\n+new"}
        ]}}}),
    );
    assert!(
        session
            .receive(
                json!({"method":"item/fileChange/requestApproval","id":"patch-id","params":{
                    "threadId":"thread","turnId":"current","itemId":"patch","grantRoot":"/demo"
                }})
            )
            .is_none()
    );
    let prompt = json!(events.try_recv().unwrap())["prompt"].clone();
    assert!(prompt["details"].as_str().unwrap().contains("/demo/note"));
    assert!(prompt["details"].as_str().unwrap().contains("-old\n+new"));
    assert_eq!(prompt["grantRoot"], "/demo");
    assert_eq!(
        answer(&mut session, 1, &prompt, true),
        Some(json!({"id":"patch-id","result":{"decision":"accept"}}))
    );
    events.try_recv().unwrap();
    for allow in [true, false] {
        let permissions = json!({"network":{"enabled":true},"fileSystem":{"read":["/demo"]}});
        let id = if allow { 2 } else { 3 };
        let req = json!({"id":id,"method":"item/permissions/requestApproval","params":{
            "threadId":"thread","turnId":"current","itemId":"access","cwd":"/demo",
            "permissions":permissions
        }});
        assert_eq!(session.receive(req), None);
        let prompt = json!(events.try_recv().unwrap())["prompt"].clone();
        assert_eq!(prompt["kind"], "permissions");
        let expected = if allow { permissions } else { json!({}) };
        assert_eq!(
            answer(&mut session, 1, &prompt, allow),
            Some(json!({"id":id,"result":{"permissions":expected,"scope":"turn"}}))
        );
        events.try_recv().unwrap();
    }
}

#[test]
fn stale_requests_do_not_offer_approval_and_unsupported_calls_receive_an_error() {
    let (mut session, mut events) = active();
    let mut stale = command_prompt();
    stale["params"]["turnId"] = json!("past");
    assert_eq!(
        session.receive(stale).unwrap()["result"]["decision"],
        "decline"
    );
    assert!(events.is_empty());
    let answer = session
        .receive(
            json!({"method":"item/tool/requestUserInput","id":"question","params":{
                "threadId":"thread","turnId":"current","itemId":"ask"
            }}),
        )
        .unwrap();
    assert_eq!(answer["error"]["code"], -32601);
    assert!(matches!(events.try_recv(), Ok(Event::Unsupported)));
}

#[test]
fn early_prompts_wait_for_the_right_turn_and_respect_cancel_only_rejection() {
    let (mut session, result, mut rx) = begin();
    let start = session.receive(result).unwrap();
    rx.try_recv().unwrap();
    let mut req = command_prompt();
    req["params"]["availableDecisions"] = json!(["accept", "cancel"]);
    req["params"]["additionalPermissions"] = json!({"network":{"enabled":true}});
    assert!(session.receive(req).is_none());
    assert!(rx.is_empty());
    session.receive(json!({"id":start["id"],"result":{"turn":{"id":"current"}}}));
    assert!(matches!(rx.try_recv(), Ok(Event::Turn { .. })));
    let offered = json!(rx.try_recv().unwrap())["prompt"].clone();
    assert_eq!(offered["cancelTurn"], true);
    assert!(offered["details"].as_str().unwrap().contains("network"));
    assert_eq!(
        answer(&mut session, 1, &offered, false),
        Some(json!({"id":0,"result":{"decision":"cancel"}}))
    );
}
