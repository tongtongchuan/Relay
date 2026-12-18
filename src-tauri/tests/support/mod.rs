use relay::{
    codex::{Codex, Event},
    profile::{Profile, Provider},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Self {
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

pub fn save(root: &Path, url: &str, id: Option<Uuid>, key: &str) -> Provider {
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

pub async fn next<T>(rx: &mut mpsc::UnboundedReceiver<T>) -> T {
    timeout(Duration::from_secs(15), rx.recv())
        .await
        .expect("timed out")
        .expect("channel closed")
}

pub async fn send(codex: &Codex, root: &Path, input: Value) -> mpsc::UnboundedReceiver<Event> {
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
