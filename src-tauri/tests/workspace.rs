//! Exercise the actual desktop token command and the pinned Codex executable.
use relay::{
    Outcome,
    codex::{Activity, Codex, Event, Failure, LaunchPaths, Status},
    profile::{Problem, Profile, Provider},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::mpsc as blocking,
    thread,
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        Self(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!("workspace-test-{}", Uuid::new_v4())),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Request {
    body: Value,
    auth: String,
    release: blocking::Sender<()>,
}

fn endpoint() -> (String, mpsc::UnboundedReceiver<Request>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", server.local_addr().unwrap());
    let (tx, rx) = mpsc::unbounded_channel();
    thread::spawn(move || {
        for stream in server.incoming() {
            if tx.is_closed() {
                break;
            }
            let tx = tx.clone();
            thread::spawn(move || {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&stream);
                let mut header = String::new();
                while reader.read_line(&mut header).unwrap() != 0 && !header.ends_with("\r\n\r\n") {
                }
                if header.starts_with("GET ") {
                    write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    return;
                }
                assert!(header.starts_with("POST /v1/responses "));
                let field = |key: &str| {
                    header
                        .lines()
                        .filter_map(|s| s.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case(key))
                        .unwrap()
                        .1
                        .trim()
                        .to_owned()
                };
                let mut body = vec![0; field("content-length").parse().unwrap()];
                reader.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                let (release, gate) = blocking::channel();
                let model = body["model"].clone();
                tx.send(Request {
                    body,
                    auth: field("authorization"),
                    release,
                })
                .unwrap();
                let id = Uuid::new_v4().to_string();
                let item = json!({"id":id,"type":"message","role":"assistant","phase":"final_answer",
                    "status":"completed","content":[{"type":"output_text","text":"hello world","annotations":[]}]});
                let mut pending = item.clone();
                pending["status"] = json!("in_progress");
                pending["content"] = json!([]);
                let events = [
                    json!({"type":"response.created","response":{"id":id,"object":"response","status":"in_progress","model":model,"output":[]}}),
                    json!({"type":"response.output_item.added","output_index":0,"item":pending}),
                    json!({"type":"response.output_text.delta","item_id":id,"output_index":0,"content_index":0,"delta":"hello"}),
                    json!({"type":"response.output_text.delta","item_id":id,"output_index":0,"content_index":0,"delta":" world"}),
                    json!({"type":"response.output_item.done","output_index":0,"item":item}),
                    json!({"type":"response.completed","response":{"id":id,"object":"response","model":model,
                        "status":"completed","output":[item],"usage":{"input_tokens":10,"output_tokens":5,"total_tokens":15}}}),
                ];
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
                for (n, mut event) in events.into_iter().enumerate() {
                    if n == 3 && gate.recv_timeout(Duration::from_secs(20)).is_err() {
                        return;
                    }
                    event["sequence_number"] = json!(n);
                    write!(
                        stream,
                        "event: {}\ndata: {event}\n\n",
                        event["type"].as_str().unwrap()
                    )
                    .unwrap();
                    stream.flush().unwrap();
                }
            });
        }
    });
    (url, rx)
}

fn save(root: &Path, url: &str, id: Option<Uuid>, key: &str) -> Provider {
    let input = serde_json::from_value(
        json!({"name":"Test","baseUrl":url,"models":["relay-test","alternate"],"id":id,"key":key}),
    )
    .unwrap();
    Profile::open(root.to_owned())
        .unwrap()
        .save_provider(input)
        .unwrap()
        .providers
        .into_iter()
        .find(|p| p.base_url == url)
        .unwrap()
}

async fn next<T>(rx: &mut mpsc::UnboundedReceiver<T>) -> T {
    timeout(Duration::from_secs(15), rx.recv())
        .await
        .expect("timed out")
        .expect("channel closed")
}

async fn send(codex: &Codex, root: &Path, input: Value) -> mpsc::UnboundedReceiver<Event> {
    let (tx, rx) = mpsc::unbounded_channel();
    relay::send_message(
        codex,
        Profile::open(root.to_owned()),
        serde_json::from_value(input).unwrap(),
        move |event| {
            let _ = tx.send(event);
        },
    )
    .await;
    rx
}

#[tokio::test]
async fn profile_failures_end_the_send_stream_before_codex_is_contacted() {
    let scratch = Scratch::new();
    let codex = Codex::default();
    let input = json!({
        "attempt": 1, "workspaceId":Uuid::new_v4(), "providerId":Uuid::new_v4(),
        "model":"relay-test", "text":"must not send"
    });
    let expect_failure = async |expected| {
        let mut events = send(&codex, &scratch.0, input.clone()).await;
        let event = next(&mut events).await;
        assert!(matches!(event, Event::Failed { reason: Failure::Profile(p) } if p == expected));
        assert!(events.is_closed() && events.is_empty());
    };
    expect_failure(Problem::MissingWorkspace).await;
    fs::write(scratch.0.join("settings.json"), b"broken").unwrap();
    expect_failure(Problem::Storage).await;
}

#[tokio::test]
async fn token_command_requires_one_known_provider_and_keeps_failures_silent() {
    let scratch = Scratch::new();
    let provider = save(&scratch.0, "https://example.org/v1", None, "synthetic-key");
    let id = provider.id.to_string();
    let run = async |args: &[&str]| {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_relay"));
        command
            .current_dir(&scratch.0)
            .arg("--relay-provider-token")
            .args(args)
            .kill_on_drop(true);
        timeout(Duration::from_secs(5), command.output())
            .await
            .expect("token mode did not exit")
            .unwrap()
    };
    let valid = run(&[&id]).await;
    assert!(valid.status.success());
    assert_eq!(valid.stdout, b"synthetic-key");
    assert!(valid.stderr.is_empty());
    let unknown = Uuid::new_v4().to_string();
    for args in [&[][..], &["invalid"], &[&id, "extra"], &[&unknown]] {
        let invalid = run(args).await;
        assert_eq!(invalid.status.code(), Some(1));
        assert!(invalid.stdout.is_empty() && invalid.stderr.is_empty());
    }
}

async fn partial(events: &mut mpsc::UnboundedReceiver<Event>) -> String {
    let event = next(events).await;
    let Event::Started { thread_id, .. } = event else {
        panic!("Expected thread, got {event:?}")
    };
    let mut event = next(events).await;
    while matches!(event, Event::Turn { .. } | Event::Waiting { .. }) {
        event = next(events).await;
    }
    assert!(
        matches!(&event, Event::Delta{delta,..} if delta=="hello"),
        "Expected live delta, got {event:?}"
    );
    thread_id
}

async fn finish(request: Request, events: &mut mpsc::UnboundedReceiver<Event>) {
    request.release.send(()).unwrap();
    let mut final_text = String::new();
    loop {
        match next(events).await {
            Event::Message { text, .. } => final_text = text,
            Event::Delta { .. } | Event::Waiting { .. } => (),
            Event::Completed => break,
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert_eq!(final_text, "hello world");
}

#[tokio::test]
#[ignore = "requires pnpm codex:prepare"]
async fn two_turns_preserve_context_and_key_rotation_does_not_restart_other_threads() {
    let scratch = Scratch::new();
    let root = scratch.0.join("profile");
    let cwd = scratch.0.join("项目 with spaces");
    fs::create_dir_all(&cwd).unwrap();
    let workspace_id = Profile::open(root.clone())
        .unwrap()
        .add_workspace(&cwd)
        .unwrap()
        .selected
        .unwrap();
    let (a, mut a_requests) = endpoint();
    let (b, mut b_requests) = endpoint();
    let first = save(&root, &a, None, "synthetic-A");
    let second = save(&root, &b, None, "synthetic-B");
    let codex = Codex::default();
    let mut attempt = 0;
    let mut submit = |provider: Uuid, thread: Option<&str>, text: &str| {
        attempt += 1;
        send(
            &codex,
            &root,
            json!({
                "attempt":attempt,"workspaceId": workspace_id, "providerId": provider,
                "model": "relay-test", "threadId": thread, "text": text
            }),
        )
    };
    connect(&codex, &scratch).await;

    let mut events = submit(first.id, None, "first relay marker").await;
    let thread = partial(&mut events).await;
    let one = next(&mut a_requests).await;
    assert_eq!(one.auth, "Bearer synthetic-A");
    assert_eq!(one.body["model"], "relay-test");
    finish(one, &mut events).await;

    let mut wrong = submit(second.id, Some(&thread), "must not send").await;
    assert!(matches!(
        next(&mut wrong).await,
        Event::Failed {
            reason: Failure::WrongTarget
        }
    ));
    assert!(b_requests.try_recv().is_err());

    let mut other = submit(second.id, None, "independent message").await;
    partial(&mut other).await;
    let independent = next(&mut b_requests).await;
    assert_eq!(independent.auth, "Bearer synthetic-B");
    assert!(!independent.body.to_string().contains("first relay marker"));
    let edited = save(&root, &a, Some(first.id), "synthetic-rotated");
    assert_eq!(edited.id, first.id);
    let mut events = submit(first.id, Some(&thread), "second relay marker").await;
    assert_eq!(partial(&mut events).await, thread);
    let two = next(&mut a_requests).await;
    assert_eq!(two.auth, "Bearer synthetic-rotated");
    let context = two.body["input"].to_string();
    for expected in ["first relay marker", "hello world", "second relay marker"] {
        assert!(context.contains(expected));
    }
    finish(two, &mut events).await;
    finish(independent, &mut other).await;
    codex.shutdown().await;
}

async fn connect(codex: &Codex, scratch: &Scratch) {
    let (tx, mut statuses) = mpsc::unbounded_channel();
    codex
        .connect(
            LaunchPaths {
                executable: PathBuf::from(env!("CARGO_BIN_EXE_relay")),
                package: Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/codex"),
                home: scratch.0.join("codex"),
            },
            move |s| {
                let _ = tx.send(s);
            },
        )
        .await;
    assert!(matches!(next(&mut statuses).await, Status::Ready { .. }));
}

#[tokio::test]
#[ignore = "requires pnpm codex:prepare"]
async fn interrupt_is_local_and_nondefault_threads_resume_after_restart() {
    let scratch = Scratch::new();
    let root = scratch.0.join("profile");
    let cwd = scratch.0.join("项目 with spaces");
    fs::create_dir_all(&cwd).unwrap();
    let profile = || Profile::open(root.clone()).unwrap();
    let workspace = profile().add_workspace(&cwd).unwrap().selected.unwrap();
    let (url_a, mut requests_a) = endpoint();
    let (url_b, mut requests_b) = endpoint();
    let a = save(&root, &url_a, None, "synthetic-A").id;
    let b = save(&root, &url_b, None, "synthetic-B").id;
    let codex = Codex::default();
    connect(&codex, &scratch).await;
    let submit = |attempt: u64, provider: Uuid, thread: Option<&str>, model: &str, text: &str| {
        send(
            &codex,
            &root,
            json!({"attempt":attempt,"workspaceId":workspace,
            "providerId":provider,"model":model,"threadId":thread,"text":text}),
        )
    };

    let mut events_a = submit(1, a, None, "relay-test", "only-in-A").await;
    let thread_a = partial(&mut events_a).await;
    let held = next(&mut requests_a).await;
    let mut events_b = submit(2, b, None, "relay-test", "only-in-B").await;
    let thread_b = partial(&mut events_b).await;
    let other = next(&mut requests_b).await;
    assert!(!other.body.to_string().contains("only-in-A"));
    assert_ne!(thread_a, thread_b);
    let active = codex.threads(None).await.unwrap();
    assert!(
        active
            .threads
            .iter()
            .any(|t| t.thread_id == thread_a && t.activity == Some(Activity::Generating))
    );
    let running = codex.history(&thread_a, None, 1).await.unwrap();
    assert_eq!(running.turns[0].summary.outcome, None);
    assert_eq!(
        running.turns[0].summary.activity,
        Some(Activity::Generating)
    );
    let summary = codex.latest_turn(&thread_a).await.unwrap().unwrap();
    assert_eq!(
        json!(summary),
        json!({
            "turnId":running.turns[0].summary.turn_id, "outcome":null, "activity":"generating"
        })
    );
    codex.stop(1).await.unwrap();
    loop {
        match next(&mut events_a).await {
            Event::Stopped => break,
            Event::Waiting { .. } | Event::Message { .. } | Event::Delta { .. } => (),
            event => panic!("unexpected interrupt event {event:?}"),
        }
    }
    drop(held);
    finish(other, &mut events_b).await;

    let mut switched = submit(3, b, Some(&thread_b), "alternate", "model changed").await;
    assert_eq!(partial(&mut switched).await, thread_b);
    let request = next(&mut requests_b).await;
    assert_eq!(request.body["model"], "alternate");
    assert!(request.body.to_string().contains("only-in-B"));
    finish(request, &mut switched).await;
    let saved = json!({
        "active":1, "chats":[
            {"id":1,"threadId":thread_a,"workspaceId":workspace,"providerId":a,"model":"relay-test","draft":"A draft","title":"A"},
            {"id":2,"threadId":thread_b,"workspaceId":workspace,"providerId":b,"model":"alternate","draft":"B draft","title":"B"}
        ]
    });
    profile()
        .save_chats(serde_json::from_value(saved.clone()).unwrap())
        .unwrap();
    assert_eq!(profile().default_provider(b).unwrap().providers[0].id, b);
    codex.shutdown().await;
    connect(&codex, &scratch).await;
    let restored = json!(profile().chats().unwrap());
    assert_eq!(restored, saved);
    let threads = codex.threads(None).await.unwrap().threads;
    assert!(
        threads
            .iter()
            .any(|t| t.thread_id == thread_a && t.provider_id == a)
    );
    assert!(
        threads
            .iter()
            .any(|t| t.thread_id == thread_b && t.provider_id == b)
    );
    let page = codex.history(&thread_b, None, 1).await.unwrap();
    assert_eq!(
        codex.latest_turn(&thread_b).await.unwrap().unwrap().outcome,
        Some(Outcome::Completed)
    );
    assert_eq!(
        codex.latest_turn(&thread_a).await.unwrap().unwrap().outcome,
        Some(Outcome::Stopped)
    );
    assert_eq!(page.turns[0].summary.outcome, Some(Outcome::Completed));
    assert_eq!(
        codex.history(&thread_a, None, 1).await.unwrap().turns[0]
            .summary
            .outcome,
        Some(Outcome::Stopped)
    );
    assert_eq!(page.turns[0].text, "model changed");
    assert!(page.next_cursor.is_some());
    let older = codex.history(&thread_b, page.next_cursor, 1).await.unwrap();
    assert_eq!(older.turns[0].text, "only-in-B");
    assert_eq!(older.turns[0].items[0].text, "hello world");
    assert!(older.next_cursor.is_none());

    for (i, receiver, auth, forbidden) in [
        (0, &mut requests_a, "Bearer synthetic-A", "only-in-B"),
        (1, &mut requests_b, "Bearer synthetic-B", "only-in-A"),
    ] {
        let chat = &restored["chats"][i];
        let mut input = chat.clone();
        input["attempt"] = json!(i + 4);
        input["text"] = chat["draft"].clone();
        let mut events = send(&codex, &root, input).await;
        assert_eq!(partial(&mut events).await, chat["threadId"]);
        let request = next(receiver).await;
        assert_eq!(request.auth, auth);
        assert_eq!(request.body["model"], chat["model"]);
        assert!(
            request
                .body
                .to_string()
                .contains(chat["draft"].as_str().unwrap())
        );
        assert!(!request.body.to_string().contains(forbidden));
        finish(request, &mut events).await;
    }
    // The first turn after a process restart uses a different model from
    // the one stored in the rollout. Check the actual request and context.
    codex.shutdown().await;
    connect(&codex, &scratch).await;
    let mut cold = submit(6, b, Some(&thread_b), "relay-test", "cold switch").await;
    assert_eq!(partial(&mut cold).await, thread_b);
    let switched = next(&mut requests_b).await;
    assert_eq!(switched.body["model"], "relay-test");
    assert_eq!(switched.auth, "Bearer synthetic-B");
    assert!(switched.body.to_string().contains("B draft"));
    assert!(!switched.body.to_string().contains("only-in-A"));
    finish(switched, &mut cold).await;
    let changed = save(&root, &format!("{url_b}/other"), Some(a), "other");
    assert_ne!(changed.id, a);
    let mut stale = submit(7, a, Some(&thread_a), "relay-test", "do not redirect").await;
    assert!(matches!(
        next(&mut stale).await,
        Event::Failed {
            reason: Failure::Profile(Problem::MissingProvider)
        }
    ));
    assert_eq!(
        codex.history(&thread_a, None, 1).await.unwrap().turns[0].text,
        "A draft"
    );
    assert!(requests_b.try_recv().is_err());
    codex.shutdown().await;
}

#[tokio::test]
#[ignore = "requires pnpm codex:prepare"]
async fn image_only_messages_reach_the_endpoint_and_return_in_codex_history() {
    let scratch = Scratch::new();
    let root = scratch.0.join("profile");
    let path = scratch.0.join("Images");
    fs::create_dir_all(&path).unwrap();
    let profile = || Profile::open(root.clone()).unwrap();
    let workspace = profile().add_workspace(&path).unwrap().selected.unwrap();
    let (url, mut requests) = endpoint();
    let provider = save(&root, &url, None, "synthetic-images");
    let data = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let id = profile().store_image(data).unwrap();
    let codex = Codex::default();
    connect(&codex, &scratch).await;
    let input = json!({"attempt":1,"workspaceId":workspace,"providerId":provider.id,
        "model":"relay-test","text":"","images":[id]});
    let mut events = send(&codex, &root, input.clone()).await;
    let thread = partial(&mut events).await;
    let request = next(&mut requests).await;
    let part = request.body["input"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .unwrap();
    assert!(
        part["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["type"] == "input_image" && p["image_url"] == data)
    );
    assert!(!part.to_string().contains("profile/images"));
    finish(request, &mut events).await;
    codex.shutdown().await;
    connect(&codex, &scratch).await;
    let mut page = codex.history(&thread, None, 20).await.unwrap();
    assert_eq!(page.turns[0].images, vec![data]);
    fs::remove_file(root.join("images").join(id.to_string())).unwrap();
    page.cache_images(&profile());
    assert_eq!(page.turns[0].images, vec![id.to_string()]);
    assert_eq!(profile().image(id).unwrap(), data);
    fs::remove_file(root.join("images").join(id.to_string())).unwrap();
    let mut failed = send(&codex, &root, input.clone()).await;
    assert!(matches!(
        next(&mut failed).await,
        Event::Failed {
            reason: Failure::Profile(Problem::MissingImage)
        }
    ));
    profile().save_provider(serde_json::from_value(json!({
        "id":provider.id,"name":"example","models":provider.models,"baseUrl":url,"textOnlyModels":["relay-test"]
    })).unwrap()).unwrap();
    let mut blocked = send(&codex, &root, input).await;
    assert!(matches!(
        next(&mut blocked).await,
        Event::Failed {
            reason: Failure::Profile(Problem::TextOnlyModel)
        }
    ));
    assert!(requests.try_recv().is_err());
    codex.shutdown().await;
}
