use std::borrow::Cow;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

/// The timeline parses each message separately. Scope the labels that the
/// Markdown parser resolved in that message before joining the document.
pub(super) fn scope(source: &str, number: usize) -> Cow<'_, str> {
    if !source.contains('[') || !source.contains("]:") {
        return Cow::Borrowed(source);
    }
    let parser = Parser::new_ext(source, Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES);
    let prefix = format!("relay-{number}-");
    let mut edits = Vec::new();
    for (_, definition) in parser.reference_definitions().iter() {
        edits.push((definition.span.start + 1, prefix.clone()));
    }
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::FootnoteDefinition(_)) | Event::FootnoteReference(_) => {
                edits.push((range.start + 2, prefix.clone()));
            }
            Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. }) => {
                match link_type {
                    LinkType::Reference => {
                        if let Some(index) = source[range.clone()].rfind("][") {
                            edits.push((range.start + index + 2, prefix.clone()));
                        }
                    }
                    // Keep the visible label intact. For [label][] the
                    // parser's span ends just before the empty brackets.
                    LinkType::Collapsed if source[range.end..].starts_with("[]") => {
                        edits.push((range.end + 1, format!("{prefix}{id}")));
                    }
                    LinkType::Shortcut => edits.push((range.end, format!("[{prefix}{id}]"))),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if edits.is_empty() {
        return Cow::Borrowed(source);
    }
    edits.sort_unstable_by_key(|(offset, _)| *offset);
    let mut result = String::with_capacity(source.len());
    let mut start = 0;
    for (at, insertion) in edits {
        result.push_str(&source[start..at]);
        result.push_str(&insertion);
        start = at;
    }
    result.push_str(&source[start..]);
    Cow::Owned(result)
}
