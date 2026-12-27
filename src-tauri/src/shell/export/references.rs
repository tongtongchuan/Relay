use std::{borrow::Cow, collections::BTreeSet};

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

/// The timeline parses each message separately. Scope the labels that the
/// Markdown parser resolved and display raw HTML literally, as in Relay.
pub(super) fn scope(source: &str, number: impl std::fmt::Display) -> Cow<'_, str> {
    if !source.contains('<') && !source.contains("]:") {
        return Cow::Borrowed(source);
    }
    let parser = Parser::new_ext(source, Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES);
    let prefix = format!("relay-{number}-");
    let mut edits = Vec::new();
    // Leading label whitespace is ignored by Markdown. Put the prefix
    // inside it, so [doc][ link] still resolves to a definition of [link].
    let label_start = |at: usize| source.len() - source[at..].trim_start().len();
    for (_, definition) in parser.reference_definitions().iter() {
        edits.push((label_start(definition.span.start + 1), prefix.clone()));
    }
    // pulldown exposes only the first definition of a label. Duplicates
    // also disappear from the event stream. Exclude candidates belonging
    // to visible blocks (including code) before scoping the rest.
    let mut duplicates = BTreeSet::new();
    let mut from = 0;
    for (end, _) in source.match_indices("]:") {
        if let Some(index) = source[from..end].rfind('[') {
            let open = from + index;
            let label = source[open + 1..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(first) = parser.reference_definitions().get(&label)
                && first.span.start != open
            {
                duplicates.insert(open);
            }
        }
        from = end + 2;
    }
    for (event, range) in parser.into_offset_iter() {
        if !duplicates.is_empty()
            && matches!(
                event,
                Event::Start(
                    Tag::Paragraph
                        | Tag::CodeBlock(_)
                        | Tag::HtmlBlock
                        | Tag::Table(_)
                        | Tag::Heading { .. }
                ) | Event::Code(_)
                    | Event::Text(_)
                    | Event::InlineHtml(_)
            )
        {
            while let Some(&offset) = duplicates.range(range.clone()).next() {
                duplicates.remove(&offset);
            }
        }
        match event {
            // An unterminated comment or raw HTML block can consume every
            // later role heading. Code and autolinks have distinct events.
            Event::Html(_) | Event::InlineHtml(_) => {
                for (index, _) in source[range.clone()].match_indices('<') {
                    edits.push((range.start + index, "\\".to_owned()));
                }
            }
            Event::Start(Tag::FootnoteDefinition(_)) | Event::FootnoteReference(_) => {
                edits.push((range.start + 2, prefix.clone()));
            }
            Event::Start(Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. }) => {
                match link_type {
                    LinkType::Reference => {
                        if let Some(index) = source[range.clone()].rfind("][") {
                            edits.push((label_start(range.start + index + 2), prefix.clone()));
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
    edits.extend(
        duplicates
            .into_iter()
            .map(|open| (label_start(open + 1), prefix.clone())),
    );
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
