//! Exercise the public session boundary with a real child and two OS pipes.
//! The mock never ships as a Relay binary or executes a requested command.
mod support;
use relay::{
    codex::{Codex, ConnectionError, Event, Failure, LaunchPaths, Status},
    profile::Profile,
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead},
    time::Duration,
};
use support::{Scratch, next, save, send};
use tokio::{sync::mpsc, time};
use uuid::Uuid;

fn server() {
    let mut lines = io::stdin().lock().lines();
    let mut read = || -> Value { serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap() };
    let init = read();
    assert_eq!(init["method"], "initialize");
    println!(
        "{}",
        json!({"id":init["id"], "result":{
            "userAgent":"fixture/1", "codexHome":env::current_dir().unwrap(), "platformOs":env::consts::OS
        }})
    );
    assert_eq!(read()["method"], "initialized");

    let first = read();
    let second = read();
    for request in [second, first] {
        let thread = &request["params"]["threadId"];
        println!(
            "{}",
            json!({"id":request["id"],"result":{"data":[{"id":thread,"status":"completed"}]}})
        );
    }

    let start = read();
    assert_eq!(start["method"], "thread/start");
    let params = &start["params"];
    let mut result = json!({
        "model":params["model"],"modelProvider":params["modelProvider"],"cwd":params["cwd"]
    });
    let mut thread = result.clone();
    thread["id"] = json!("chat");
    result["thread"] = thread;
    println!("{}", json!({"id":start["id"], "result":result}));
    let turn = read();
    assert_eq!(turn["method"], "turn/start");
    let approval = json!({"id":"callback","method":"item/commandExecution/requestApproval","params":{
        "threadId":"chat","turnId":"turn","itemId":"item","command":"printf synthetic","cwd":params["cwd"],
        "availableDecisions":["accept","decline"]
    }});
    println!("{approval}");
    println!("{approval}");
    println!(
        "{}",
        json!({"id":turn["id"], "result":{"turn":{"id":"turn"}}})
    );
    for line in lines {
        let answer: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if answer["method"] == "thread/turns/list" {
            continue;
        }
        assert_eq!(
            answer,
            json!({"id":"callback","result":{"decision":"decline"}})
        );
        // Prove we received the original callback ID, then exit mid-turn.
        println!(
            "{}",
            json!({"method":"item/agentMessage/delta","params":{
                "threadId":"chat","turnId":"turn","itemId":"reply","delta":"declined"
            }})
        );
        return;
    }
    // A replaced child can still write to stdout after Relay closes its stdin.
    println!(
        "{}",
        json!({"method":"turn/completed","params":{
            "threadId":"chat","turn":{"id":"turn","status":"completed"}
        }})
    );
    fs::write("late-event-sent", []).unwrap();
}

async fn exercise() {
    let scratch = Scratch::new();
    let bin = scratch.0.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let server = bin.join(format!("codex-app-server{}", env::consts::EXE_SUFFIX));
    fs::copy(env::current_exe().unwrap(), server).unwrap();
    let root = scratch.0.join("profile");
    let id = Profile::open(root.clone())
        .unwrap()
        .add_workspace(&scratch.0)
        .unwrap()
        .selected
        .unwrap();
    let provider = save(&root, "https://example.org/v1", None, "synthetic");
    let codex = Codex::default();
    let connect = async || {
        let (tx, mut rx) = mpsc::unbounded_channel();
        codex
            .connect(
                LaunchPaths {
                    executable: env!("CARGO_BIN_EXE_relay").into(),
                    package: scratch.0.clone(),
                    home: scratch.0.join("codex"),
                },
                move |s| {
                    tx.send(s).unwrap();
                },
            )
            .await;
        assert!(matches!(next(&mut rx).await, Status::Ready { .. }));
        rx
    };
    let prompt = async |attempt: u64| {
        let (a, b) = tokio::join!(codex.latest_turn("a"), codex.latest_turn("b"));
        assert_eq!(a.unwrap().unwrap().turn_id, "a");
        assert_eq!(b.unwrap().unwrap().turn_id, "b");
        let mut events = send(
            &codex,
            &root,
            json!({"attempt":attempt, "workspaceId":id,
            "providerId":provider.id, "model":"relay-test","text":"synthetic"}),
        )
        .await;
        assert!(matches!(next(&mut events).await, Event::Started { .. }));
        assert!(matches!(next(&mut events).await, Event::Turn { .. }));
        let event = json!(next(&mut events).await);
        assert_eq!(event["type"], "approval");
        let token: Uuid = serde_json::from_value(event["prompt"]["token"].clone()).unwrap();
        (events, token)
    };

    let mut previous = connect().await;
    let (mut replaced, old) = prompt(1).await;
    // The mock waits for a decision and never answers this read.
    time::pause();
    assert!(matches!(
        codex.latest_turn("unanswered").await,
        Err(Failure::Timeout)
    ));
    time::resume();

    let mut current = connect().await;
    assert!(scratch.0.join("codex/late-event-sent").is_file());
    assert!(previous.recv().await.is_none());
    assert!(matches!(
        next(&mut replaced).await,
        Event::Failed {
            reason: Failure::Offline
        }
    ));
    assert!(replaced.recv().await.is_none());
    let (mut live, token) = prompt(2).await;
    assert_eq!(
        codex.decide(2, old, true).await,
        Err(Failure::ExpiredApproval)
    );
    codex.decide(2, token, false).await.unwrap();
    assert!(matches!(next(&mut live).await, Event::Resolved {token: t} if t == token));
    assert!(matches!(next(&mut live).await, Event::Delta {delta, ..} if delta == "declined"));
    assert!(matches!(
        next(&mut live).await,
        Event::Failed {
            reason: Failure::Offline
        }
    ));
    assert!(live.recv().await.is_none());
    assert!(matches!(
        next(&mut current).await,
        Status::Failed {
            reason: ConnectionError::Disconnected
        }
    ));
    codex.shutdown().await;
}

fn main() {
    match env::args().nth(1).as_deref() {
        Some("--listen") => server(),
        Some("--list") => println!("stdio_recovery: test"),
        Some("--ignored") => (),
        _ => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                time::timeout(Duration::from_secs(90), exercise())
                    .await
                    .unwrap();
                println!("test stdio_recovery ... ok");
            }),
    }
}
