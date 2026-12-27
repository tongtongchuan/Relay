use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use super::HistorySnapshot;
use crate::codex::mapping::display_name;
use crate::core::model::{Attachment, TimelineItemKind};
use crate::core::references::reference_blocks;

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
        self.display_fragments(false)
    }

    // Keep search offsets compatible with the existing index. Quoting
    // also needs a textual representation of visible checkbox state.
    pub(crate) fn display_fragments(&self, quoting: bool) -> Vec<Fragment<'_>> {
        let mut fragments = Vec::new();
        for (item_index, item) in self.items.iter().enumerate() {
            let Some(turn_id) = item.turn_id.as_deref() else {
                continue;
            };
            let (kind, role, text, attachments) = match &item.kind {
                TimelineItemKind::UserMessage {
                    text, attachments, ..
                } => (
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
            let (display, spans) = if kind == FragmentKind::UserMessage {
                visible_user_text(text, quoting)
            } else {
                visible_text(text, quoting)
            };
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

// GFM numbers notes by first use, then displays just the referenced
// definitions at the end. Keep their original offsets when moving them.
fn reading_order(source: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES;
    let mut body = Parser::new_ext(source, options).into_offset_iter();
    let mut definitions = HashMap::new();
    let mut pending = VecDeque::new();
    let mut numbers = HashMap::new();
    let mut note = VecDeque::new();
    std::iter::from_fn(move || {
        loop {
            let Some((event, range)) = body.next().or_else(|| note.pop_front()) else {
                let label = pending.pop_front()?;
                note = definitions.remove(&label).unwrap_or_default();
                continue;
            };
            match event {
                Event::Start(Tag::FootnoteDefinition(label)) => {
                    let contents = body
                        .by_ref()
                        .take_while(|(event, _)| {
                            !matches!(event, Event::End(TagEnd::FootnoteDefinition))
                        })
                        .collect();
                    definitions.entry(label.to_lowercase()).or_insert(contents);
                }
                Event::FootnoteReference(label) => {
                    let key = label.to_lowercase();
                    let next = numbers.len() + 1;
                    let number = numbers.entry(key.clone()).or_insert_with(|| {
                        pending.push_back(key);
                        next
                    });
                    return Some((Event::Text(number.to_string().into()), range));
                }
                _ => return Some((event, range)),
            }
        }
    })
}

fn visible_user_text(source: &str, quoting: bool) -> (String, Vec<TextSpan>) {
    let blocks = reference_blocks(source);
    if blocks.is_empty() {
        return visible_text(source, quoting);
    }
    let mut display = String::new();
    let mut spans = Vec::new();
    let mut append_part = |range: Range<usize>| {
        let (part, offsets) = visible_text(&source[range.clone()], quoting);
        if part.is_empty() {
            return;
        }
        if !display.is_empty() && !display.ends_with('\n') {
            display.push('\n');
        }
        let base = display.len();
        display.push_str(&part);
        // Keep the original Markdown as the source for every search hit.
        spans.extend(offsets.into_iter().map(|span| TextSpan {
            display: base + span.display.start..base + span.display.end,
            source: range.start + span.source.start..range.start + span.source.end,
        }));
    };
    let mut cursor = 0;
    for block in blocks {
        if cursor < block.start {
            // Like the renderer, exclude the newline before the opener.
            let part = &source[cursor..block.start];
            let part = part
                .strip_suffix("\r\n")
                .or_else(|| part.strip_suffix('\n'))
                .unwrap_or(part);
            append_part(cursor..cursor + part.len());
        }
        cursor = block.end;
        if !quoting {
            append_part(block);
        }
    }
    if cursor < source.len() {
        append_part(cursor..source.len());
    }
    (display, spans)
}

fn visible_text(source: &str, include_tasks: bool) -> (String, Vec<TextSpan>) {
    let mut display = String::new();
    let mut spans = Vec::new();
    let mut separator = None;
    for (event, mut range) in reading_order(source) {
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
            Event::TaskListMarker(checked) if include_tasks => {
                if checked {
                    "[x] ".into()
                } else {
                    "[ ] ".into()
                }
            }
            Event::Code(value) => value,
            Event::Text(value) | Event::Html(value) | Event::InlineHtml(value) => value,
            Event::SoftBreak | Event::HardBreak => "\n".into(),
            // Flush the preceding cell or row separator even if this cell
            // contains no text. A leading empty cell still occupies a column.
            Event::Start(Tag::TableCell) => "".into(),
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
            && (sep == '\t' || (!display.is_empty() && !display.ends_with('\n')))
        {
            display.push(sep);
        }
        if inline_code {
            inline_code_spans(source, range, &text, &mut display, &mut spans);
        } else {
            append(&mut display, &mut spans, &text, range);
        }
    }
    (display, spans)
}

fn append(display: &mut String, spans: &mut Vec<TextSpan>, text: &str, source: Range<usize>) {
    if !text.is_empty() {
        let start = display.len();
        display.push_str(text);
        spans.push(TextSpan {
            display: start..display.len(),
            source,
        });
    }
}

fn inline_code_spans(
    source: &str,
    range: Range<usize>,
    value: &str,
    display: &mut String,
    spans: &mut Vec<TextSpan>,
) {
    let raw = &source[range.clone()];
    let ticks = raw.bytes().take_while(|b| *b == b'`').count();
    let inner = &raw[ticks..raw.len() - ticks];
    let pad = inner.starts_with([' ', '\n', '\r'])
        && inner.ends_with([' ', '\n', '\r'])
        && !value.bytes().all(|b| b == b' ');
    let mut from = range.start + ticks + usize::from(pad);
    let mut end = range.end - ticks - usize::from(pad);
    // A padded CRLF consumes the whole break in remark. pulldown
    // already stripped one of the two spaces it produced for it.
    let mut rest = value;
    if pad && inner.starts_with("\r\n") {
        from += 1;
        rest = rest.strip_prefix(' ').unwrap_or(rest);
    }
    if pad && inner.ends_with("\r\n") {
        end -= 1;
    }
    let raw = &source[from..end];
    if !inner.contains(['\r', '\n']) {
        // GFM removes one escape before a pipe even inside table code.
        if raw.len() != value.len() {
            let base = from;
            for (index, _) in raw.match_indices(r"\|") {
                let at = base + index;
                append(display, spans, &source[from..at], from..at);
                append(display, spans, "|", at..at + 2);
                from = at + 2;
            }
        }
        append(display, spans, &source[from..end], from..end);
        return;
    }

    // pulldown strips list/quote prefixes and emits one space per CR or
    // LF. Match each literal run against that value, folding CRLF once
    // as remark does, without mapping the next word onto its prefix.
    while from < end {
        let line_end = source[from..end]
            .find(['\r', '\n'])
            .map_or(end, |n| from + n);
        let mut line = &source[from..line_end];
        while !rest.starts_with(line) && line.starts_with(['>', ' ', '\t']) {
            line = &line[1..];
        }
        append(display, spans, line, line_end - line.len()..line_end);
        if line_end == end {
            break;
        }
        rest = rest.strip_prefix(line).unwrap_or(rest);
        let width = if source[line_end..end].starts_with("\r\n") {
            2
        } else {
            1
        };
        from = line_end + width;
        rest = rest.get(width..).unwrap_or_default();
        append(display, spans, " ", line_end..from);
    }
}
