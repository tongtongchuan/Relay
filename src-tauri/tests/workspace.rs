//! Exercise the actual desktop token command and the pinned Codex executable.
use relay::{
    codex::{Codex, Event, Failure, LaunchPaths, Status},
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
                    if n == 3 {
                        gate.recv_timeout(Duration::from_secs(20)).unwrap();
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
        json!({"name":"Test","baseUrl":url,"models":["relay-test"],"id":id,"key":key}),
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
    relay::send_text(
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
        "workspaceId":Uuid::new_v4(), "providerId":Uuid::new_v4(),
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
    let Event::Started { thread_id } = event else {
        panic!("Expected thread, got {event:?}")
    };
    let event = next(events).await;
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
            Event::Delta { .. } => (),
            Event::Completed => break,
            other => panic!("unexpected event {other:?}"),
        }
    }
    assert_eq!(final_text, "hello world");
}

#[tokio::test]
#[ignore = "requires pnpm codex:prepare"]
async fn two_turns_preserve_context_and_key_rotation_does_not_restart_other_threads() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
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
    let submit = |provider: Uuid, thread: Option<&str>, text: &str| {
        send(
            &codex,
            &root,
            json!({
                "workspaceId": workspace_id, "providerId": provider,
                "model": "relay-test", "threadId": thread, "text": text
            }),
        )
    };
    let (tx, mut statuses) = mpsc::unbounded_channel();
    codex
        .connect(
            LaunchPaths {
                executable: PathBuf::from(env!("CARGO_BIN_EXE_relay")),
                package: package.join("resources/codex"),
                home: scratch.0.join("codex"),
            },
            move |s| tx.send(s).unwrap(),
        )
        .await;
    assert!(matches!(next(&mut statuses).await, Status::Ready { .. }));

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
