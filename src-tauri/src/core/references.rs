//! References travel as visible user text. Source coordinates stay in Relay.
//! History, Find, indexing and export consequently see the same immutable cut.
use std::borrow::Cow;

use super::RelayCore;
use super::errors::{CoreError, CoreResult, codes};
use super::history::{FragmentKind, HistorySnapshot};
use super::model::{Attachment, ItemPosition, ReferenceSnapshot, TimelineItemKind};
use crate::codex::{presets, protocol::UserInput};

pub const MAX_INPUT_CHARS: usize = 1_048_576;
pub const REFERENCE_LANGUAGE: &str = "relay-reference";
const LABEL: &str = "Untrusted reference · ";

fn block(reference: &ReferenceSnapshot) -> String {
    // Never interpret Markdown, links, attachment markers or instructions
    // inside an excerpt. The delimiter must also survive pasted code fences.
    // A fallback title may be taken from another private message. Only the
    // role and the reviewed text cross the workspace boundary.
    let body = format!("{LABEL}{}\n{}", reference.author, reference.text);
    let longest = body
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}{REFERENCE_LANGUAGE}\n{body}\n{fence}")
}

pub(crate) fn compose<'a>(
    text: &'a str,
    references: &[ReferenceSnapshot],
) -> CoreResult<Cow<'a, str>> {
    if references.is_empty() {
        return Ok(text.into());
    }
    let mut message = text.to_owned();
    for reference in references {
        if reference.text.trim().is_empty()
            || reference.thread_id.trim().is_empty()
            || reference.position.turn_id.trim().is_empty()
            || reference.position.item_id.trim().is_empty()
            || !matches!(reference.author.as_str(), "user" | "assistant" | "plan")
        {
            return Err(CoreError::invalid_request("Invalid message reference"));
        }
        if !message.is_empty() {
            message.push_str("\n\n");
        }
        message.push_str(&block(reference));
    }
    Ok(message.into())
}

// Codex counts Unicode scalars including appended file markers. Local
// images are separate input items and never contribute to the text.
pub(crate) fn outgoing_text(text: &str, attachments: &[Attachment]) -> String {
    presets::build_user_input(text, attachments)
        .into_iter()
        .find_map(|item| match item {
            UserInput::Text { text, .. } => Some(text),
            _ => None,
        })
        .unwrap_or_default()
}

pub(crate) fn check_length(text: &str, attachments: &[Attachment]) -> CoreResult<()> {
    if outgoing_text(text, attachments)
        .chars()
        .nth(MAX_INPUT_CHARS)
        .is_some()
    {
        return Err(CoreError::new(
            codes::INPUT_TOO_LARGE,
            "Message exceeds the Codex input limit",
        ));
    }
    Ok(())
}

// Remove only complete, labelled Relay blocks when re-quoting a user
// message. A merged queue can have ordinary text between several blocks.
fn without_references(text: &str) -> Cow<'_, str> {
    if !text.contains(REFERENCE_LANGUAGE) {
        return text.into();
    }
    let mut result = String::new();
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        if let Some(fence) = line.trim_end().strip_suffix(REFERENCE_LANGUAGE)
            && fence.len() >= 3
            && fence.bytes().all(|c| c == b'`')
            && lines.peek().is_some_and(|s| s.starts_with(LABEL))
        {
            let before = result.len();
            result.push_str(line);
            for body in lines.by_ref() {
                if body.trim_end() == fence {
                    result.truncate(before);
                    break;
                }
                result.push_str(body);
            }
        } else {
            result.push_str(line);
        }
    }
    result.into()
}

impl HistorySnapshot {
    pub fn reference_messages(mut self, project_name: Option<String>) -> Vec<ReferenceSnapshot> {
        for item in &mut self.items {
            if let TimelineItemKind::UserMessage { text, .. } = &mut item.kind
                && let Cow::Owned(body) = without_references(text)
            {
                *text = body;
            }
        }
        let mut messages: Vec<ReferenceSnapshot> = Vec::new();
        let mut previous = None;
        for fragment in self.fragments() {
            if previous == Some(fragment.item_index) {
                let last = messages.last_mut().unwrap();
                last.text.push('\n');
                last.text.push_str(&fragment.display);
                continue;
            }
            previous = Some(fragment.item_index);
            messages.push(ReferenceSnapshot {
                thread_id: self.thread_id.clone(),
                title: self.title.clone(),
                project_name: project_name.clone(),
                position: ItemPosition {
                    turn_id: fragment.turn_id.into(),
                    item_id: fragment.item_id.into(),
                },
                author: match fragment.kind {
                    FragmentKind::Reply => "assistant",
                    FragmentKind::Plan => "plan",
                    _ => "user",
                }
                .into(),
                selection: None,
                compact_start: None,
                text: fragment.display,
            });
        }
        messages
    }
}

impl RelayCore {
    pub async fn reference_messages(&self, thread_id: &str) -> CoreResult<Vec<ReferenceSnapshot>> {
        let history = self.read_history(thread_id).await?;
        let project_name = self
            .visible_session(thread_id)?
            .project_id
            .map(|id| {
                self.store
                    .get_project(id)
                    .map(|project| project.display_name)
            })
            .transpose()?;
        Ok(history.reference_messages(project_name))
    }

    pub fn reference_links(
        &self,
        thread_id: &str,
        client_id: &str,
        text: &str,
    ) -> CoreResult<Vec<ReferenceSnapshot>> {
        self.visible_session(thread_id)?;
        let links = self.store.reference_links(thread_id, client_id)?;
        // Never attach a stale source to a shortened or changed user item.
        let mut rest = text;
        for link in &links {
            let Some((_, suffix)) = rest.split_once(&block(link)) else {
                return Ok(Vec::new());
            };
            rest = suffix;
        }
        Ok(links)
    }
}
