//! Desktop data and Codex sessions are usable without a running WebView.
pub mod codex;
pub mod profile;

use codex::{Codex, Event, Failure};
use profile::{Problem, Profile};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A terminal result shared by the chat index and history pages.
#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Completed,
    Stopped,
    Failed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendInput {
    attempt: u64,
    workspace_id: Uuid,
    provider_id: Uuid,
    model: String,
    thread_id: Option<String>,
    text: String,
    #[serde(default)]
    images: Vec<Uuid>,
}

/// Resolve each submission against the current profile. Even failures to open
/// the profile terminate the same event stream as a failed Codex turn.
pub async fn send_message(
    codex: &Codex,
    profile: Result<Profile, Problem>,
    input: SendInput,
    report: impl Fn(Event) + Send + 'static,
) {
    let target = profile.and_then(|p| {
        let target = p.target(input.workspace_id, input.provider_id, input.model)?;
        if !input.images.is_empty() && target.provider.text_only_models.contains(&target.model) {
            return Err(Problem::TextOnlyModel);
        }
        Ok((target, p.attachments(&input.images)?))
    });
    match target {
        Ok((target, images)) => {
            codex
                .send(
                    target,
                    input.attempt,
                    input.thread_id,
                    input.text,
                    images,
                    report,
                )
                .await
        }
        Err(error) => report(Event::Failed {
            reason: Failure::Profile(error),
        }),
    }
}
