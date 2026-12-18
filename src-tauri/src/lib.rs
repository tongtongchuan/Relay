//! Desktop data and Codex sessions are usable without a running WebView.
pub mod codex;
pub mod profile;

use codex::{Codex, Event, Failure};
use profile::{Problem, Profile};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendInput {
    attempt: u64,
    workspace_id: Uuid,
    provider_id: Uuid,
    model: String,
    thread_id: Option<String>,
    text: String,
}

/// Resolve each submission against the current profile. Even failures to open
/// the profile terminate the same event stream as a failed Codex turn.
pub async fn send_text(
    codex: &Codex,
    profile: Result<Profile, Problem>,
    input: SendInput,
    report: impl Fn(Event) + Send + 'static,
) {
    let target = profile.and_then(|p| p.target(input.workspace_id, input.provider_id, input.model));
    match target {
        Ok(target) => {
            codex
                .send(target, input.attempt, input.thread_id, input.text, report)
                .await
        }
        Err(error) => report(Event::Failed {
            reason: Failure::Profile(error),
        }),
    }
}
