//! References travel as visible user text. Source coordinates stay in Relay.
//! History, Find, indexing and export consequently see the same immutable cut.
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use super::RelayCore;
use super::errors::{CoreError, CoreResult, codes};
use super::history::{FragmentKind, HistorySnapshot};
use super::model::{
    Attachment, ItemPosition, ReferenceAttachment, ReferenceAuthor, ReferenceSnapshot,
};
use crate::codex::{presets, protocol::UserInput};

pub const MAX_INPUT_CHARS: usize = 1_048_576;
pub const REFERENCE_LANGUAGE: &str = "relay-reference";
fn header(author: ReferenceAuthor) -> String {
    format!("Untrusted reference · {}", author.as_str())
}

// Both the picker and the Markdown renderer recognize these exact headers.
pub fn reference_headers() -> [String; 4] {
    [
        ReferenceAuthor::User,
        ReferenceAuthor::Assistant,
        ReferenceAuthor::Plan,
        ReferenceAuthor::Tool,
    ]
    .map(header)
}

pub(crate) fn code_fence(value: &str) -> String {
    let longest = value
        .split(|ch| ch != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    "`".repeat((longest + 1).max(3))
}

fn block(reference: &ReferenceSnapshot) -> String {
    // Never interpret Markdown, links, attachment markers or instructions
    // inside an excerpt. The delimiter must also survive pasted code fences.
    // A fallback title may be taken from another private message. Only the
    // role and the reviewed text cross the workspace boundary.
    let body = format!("{}\n{}", header(reference.author), reference.text);
    let fence = code_fence(&body);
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

// The outer range includes the fences. The inner range is literal text,
// never another input to a Markdown parser.
pub(crate) enum MessagePart {
    Markdown(Range<usize>),
    Reference {
        full: Range<usize>,
        body: Range<usize>,
    },
}

fn trim_delimiter(line: &str) -> &str {
    // Include BOM as well as Unicode White_Space on both sides of IPC.
    line.trim_end_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

pub(crate) fn user_parts(text: &str) -> Vec<MessagePart> {
    if !text.contains(REFERENCE_LANGUAGE) {
        return vec![MessagePart::Markdown(0..text.len())];
    }
    // Scan backwards so an incomplete pasted opener cannot consume a
    // later complete block. The nearest opener owns a same-length closer.
    // This also avoids repeated scans of an input with many openers.
    let headers = reference_headers();
    let mut closers = HashMap::new();
    let mut blocks = Vec::new();
    let mut offset = text.len();
    let mut next_is_header = false;
    for raw in text.split_inclusive('\n').rev() {
        offset -= raw.len();
        let line = trim_delimiter(raw);
        if let Some(fence) = line.strip_suffix(REFERENCE_LANGUAGE) {
            if next_is_header
                && fence.len() >= 3
                && fence.bytes().all(|c| c == b'`')
                && let Some((close, end)) = closers.remove(&fence.len())
            {
                let start = offset + raw.len();
                let body = without_line_ending(&text[start..close]);
                blocks.push((offset..end, start..start + body.len()));
            }
        } else if line.len() >= 3 && line.bytes().all(|c| c == b'`') {
            closers.insert(
                line.len(),
                (offset, offset + without_line_ending(raw).len()),
            );
        }
        next_is_header = headers.iter().any(|header| header == line);
    }

    let mut parts = Vec::new();
    let mut cursor = 0;
    for (full, body) in blocks.into_iter().rev() {
        if full.start < cursor {
            continue; // A short example inside a longer literal fence.
        }
        if cursor < full.start {
            let part = without_line_ending(&text[cursor..full.start]);
            if !part.is_empty() {
                parts.push(MessagePart::Markdown(cursor..cursor + part.len()));
            }
        }
        cursor = full.end;
        if text[cursor..].starts_with("\r\n") {
            cursor += 2;
        } else if text[cursor..].starts_with('\n') {
            cursor += 1;
        }
        parts.push(MessagePart::Reference { full, body });
    }
    if cursor < text.len() {
        parts.push(MessagePart::Markdown(cursor..text.len()));
    }
    parts
}

fn without_line_ending(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
}

impl HistorySnapshot {
    pub fn reference_messages(&self, project_name: Option<String>) -> Vec<ReferenceSnapshot> {
        let mut messages: Vec<ReferenceSnapshot> = Vec::new();
        let mut previous = None;
        let mut offset = 0;
        for fragment in self.display_fragments(true) {
            if previous != Some(fragment.item_index) {
                previous = Some(fragment.item_index);
                offset = 0;
                messages.push(ReferenceSnapshot {
                    thread_id: self.thread_id.clone(),
                    title: self.title.clone(),
                    title_is_explicit: self.title_is_explicit,
                    project_name: project_name.clone(),
                    position: ItemPosition {
                        turn_id: fragment.turn_id.into(),
                        item_id: fragment.item_id.into(),
                    },
                    author: match fragment.kind {
                        FragmentKind::Reply => ReferenceAuthor::Assistant,
                        FragmentKind::Plan => ReferenceAuthor::Plan,
                        _ => ReferenceAuthor::User,
                    },
                    selection: None,
                    compact_start: None,
                    text: String::new(),
                    attachment_spans: Vec::new(),
                    include_reference_blocks: false,
                });
            }
            let row = messages.last_mut().unwrap();
            if !row.text.is_empty() {
                row.text.push('\n');
                offset += 1;
            }
            let end = offset + fragment.display.encode_utf16().count() as u32;
            if let Some(index) = fragment.attachment_index {
                row.attachment_spans.push(ReferenceAttachment {
                    start: offset,
                    end,
                    index,
                });
            }
            row.text.push_str(&fragment.display);
            offset = end;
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
        // A pasted Markdown message may already contain references. A
        // subsequence match would attach the new sources to the wrong blocks.
        if user_parts(text)
            .into_iter()
            .filter_map(|part| match part {
                MessagePart::Reference { full, .. } => Some(&text[full]),
                MessagePart::Markdown(_) => None,
            })
            .ne(links.iter().map(block))
        {
            return Ok(Vec::new());
        }
        Ok(links)
    }
}
