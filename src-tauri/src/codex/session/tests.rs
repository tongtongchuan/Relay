use super::*;
use crate::profile::Provider;
use uuid::Uuid;

fn begin() -> (Session, Value, mpsc::UnboundedReceiver<Event>) {
    let mut session = Session::default();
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
    let sent = session.submit(request, Path::new("relay")).unwrap();
    assert_eq!(sent["method"], "thread/start");
    assert!(!sent.to_string().contains("private message"));
    let params = &sent["params"];
    let result = json!({
        "id":sent["id"],
        "result":{
            "cwd":cwd, "model":params["model"], "modelProvider":params["modelProvider"],
            "thread":{"cwd":cwd, "model":params["model"], "modelProvider":params["modelProvider"], "id":"thread"}
        }
    });
    (session, result, rx)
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
