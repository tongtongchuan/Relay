use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

use super::HistorySnapshot;
use crate::codex::mapping::display_name;
use crate::core::model::{Attachment, TimelineItemKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FragmentKind {
    UserMessage,
    Reply,
    Plan,
    AttachmentName,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Codex,
}

/// Half-open UTF-8 byte ranges, relative to this fragment's display and source.
/// Synthetic block/cell separators have no source and therefore no span.
#[derive(Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub display: Range<usize>,
    pub source: Range<usize>,
}

#[derive(Debug)]
pub struct Fragment<'a> {
    pub thread_id: &'a str,
    pub turn_id: &'a str,
    pub item_id: &'a str,
    pub item_index: usize,
    pub attachment_index: Option<usize>,
    pub kind: FragmentKind,
    pub role: Role,
    /// Original timeline Markdown, or just the sanitized attachment name.
    pub source: std::borrow::Cow<'a, str>,
    pub display: String,
    pub spans: Vec<TextSpan>,
}

impl Fragment<'_> {
    /// Preserve separate runs across emphasis, links and table cells. Decoded
    /// entities point to their whole spelling, never part of an escape.
    pub fn source_ranges(&self, hit: Range<usize>) -> Option<Vec<Range<usize>>> {
        if self.display.get(hit.clone())?.is_empty() {
            return None;
        }
        let ranges = self
            .spans
            .iter()
            .filter_map(|span| {
                let from = span.display.start.max(hit.start);
                let to = span.display.end.min(hit.end);
                if from >= to {
                    return None;
                }
                if span.display.len() != span.source.len() {
                    return Some(span.source.clone());
                }
                let offset = span.source.start;
                Some(offset + (from - span.display.start)..offset + (to - span.display.start))
            })
            .collect();
        Some(ranges)
    }

    /// JavaScript strings and DOM selections use UTF-16 code units.
    pub fn display_utf16(&self, hit: Range<usize>) -> Option<Range<usize>> {
        let text = self.display.get(hit.clone())?;
        let start = self.display[..hit.start].encode_utf16().count();
        Some(start..start + text.encode_utf16().count())
    }
}

pub(crate) fn attachment_name(a: &Attachment) -> Option<String> {
    display_name(a.name.as_deref().unwrap_or(&a.path))
}

impl HistorySnapshot {
    /// Positive allowlist shared by indexing and quotation. This does not
    /// traverse links, attachments, tool payloads or referenced conversations.
    pub fn fragments(&self) -> Vec<Fragment<'_>> {
        let mut fragments = Vec::new();
        for (item_index, item) in self.items.iter().enumerate() {
            let Some(turn_id) = item.turn_id.as_deref() else {
                continue;
            };
            let (kind, role, text, attachments) = match &item.kind {
                TimelineItemKind::UserMessage { text, attachments } => (
                    FragmentKind::UserMessage,
                    Role::User,
                    text,
                    attachments.as_slice(),
                ),
                TimelineItemKind::AssistantMessage { text } => {
                    (FragmentKind::Reply, Role::Codex, text, &[][..])
                }
                TimelineItemKind::Plan { text } => (FragmentKind::Plan, Role::Codex, text, &[][..]),
                _ => continue,
            };
            let (display, spans) = visible_text(text);
            if !display.trim().is_empty() {
                fragments.push(Fragment {
                    thread_id: &self.thread_id,
                    turn_id,
                    item_id: &item.id,
                    item_index,
                    attachment_index: None,
                    kind,
                    role,
                    source: text.as_str().into(),
                    display,
                    spans,
                });
            }
            for (index, a) in attachments.iter().enumerate() {
                if let Some(name) = attachment_name(a) {
                    let range = 0..name.len();
                    fragments.push(Fragment {
                        thread_id: &self.thread_id,
                        turn_id,
                        item_id: &item.id,
                        item_index,
                        attachment_index: Some(index),
                        kind: FragmentKind::AttachmentName,
                        role,
                        source: name.clone().into(),
                        display: name,
                        spans: vec![TextSpan {
                            display: range.clone(),
                            source: range,
                        }],
                    });
                }
            }
        }
        fragments
    }
}

fn visible_text(source: &str) -> (String, Vec<TextSpan>) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES;
    let mut display = String::new();
    let mut spans = Vec::new();
    let mut separator = None;
    for (event, mut range) in Parser::new_ext(source, options).into_offset_iter() {
        let inline_code = matches!(event, Event::Code(_));
        let text = match event {
            // Match remark-gfm's singleTilde: false. pulldown-cmark reports
            // both delimiters with the range of the whole struck passage.
            Event::Start(Tag::Strikethrough) | Event::End(TagEnd::Strikethrough) => {
                if source[range.clone()].starts_with("~~") {
                    continue;
                }
                if matches!(event, Event::Start(_)) {
                    range.end = range.start + 1;
                } else {
                    range.start = range.end - 1;
                }
                "~".into()
            }
            Event::Code(value) => {
                // Strip exactly the opening/closing runs. The inner text may
                // itself contain backticks, and line breaks become spaces.
                let raw = &source[range.clone()];
                let ticks = raw.bytes().take_while(|b| *b == b'`').count();
                let inner = &raw[ticks..raw.len() - ticks];
                let pad = usize::from(
                    inner.starts_with([' ', '\n', '\r'])
                        && inner.ends_with([' ', '\n', '\r'])
                        && !value.trim().is_empty(),
                );
                range.start += ticks + pad;
                range.end -= ticks + pad;
                value
            }
            Event::Text(value) | Event::Html(value) | Event::InlineHtml(value) => value,
            Event::SoftBreak | Event::HardBreak => "\n".into(),
            Event::End(TagEnd::TableCell) => {
                separator = Some('\t');
                continue;
            }
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::TableRow
                | TagEnd::TableHead
                | TagEnd::Table,
            ) => {
                separator = Some('\n');
                continue;
            }
            _ => continue,
        };
        if let Some(sep) = separator.take()
            && !display.is_empty()
            && !display.ends_with('\n')
        {
            display.push(sep);
        }
        let start = display.len();
        display.push_str(&text);
        // GFM removes one escape before a pipe even inside table code.
        // Keep the escape atomic without broadening adjacent search hits.
        if inline_code && range.len() != text.len() {
            let raw = &source[range.clone()];
            if raw.len() == text.len() + raw.matches(r"\|").count() {
                let mut from = range.start;
                let mut offset = start;
                for (index, _) in raw.match_indices(r"\|") {
                    let at = range.start + index;
                    if from < at {
                        spans.push(TextSpan {
                            display: offset..offset + (at - from),
                            source: from..at,
                        });
                        offset += at - from;
                    }
                    spans.push(TextSpan {
                        display: offset..offset + 1,
                        source: at..at + 2,
                    });
                    offset += 1;
                    from = at + 2;
                }
                if from < range.end {
                    spans.push(TextSpan {
                        display: offset..display.len(),
                        source: from..range.end,
                    });
                }
                continue;
            }
        }
        spans.push(TextSpan {
            display: start..display.len(),
            source: range,
        });
    }
    (display, spans)
}
