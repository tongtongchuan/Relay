//! Search operates on P06 display text. The index never reads the filesystem,
//! enumerates Codex threads or stores raw Markdown and attachment paths.
mod worker;

use icu_normalizer::ComposingNormalizer;
use serde::{Deserialize, Serialize};
use specta::Type;
use unicode_segmentation::UnicodeSegmentation;

use super::model::SessionScope;
pub(crate) use worker::Indexer;

pub(crate) const SEARCH_PAGE_SIZE: usize = 20;
pub(crate) const FIND_PAGE_SIZE: usize = 50;

#[derive(Clone, Copy, Debug, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SearchCategory {
    All,
    Conversations,
    Projects,
    Messages,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub scope: Option<SessionScope>,
    pub include_archived: bool,
    pub category: SearchCategory,
    pub offset: u32,
}

#[derive(Debug, Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub groups: Vec<SearchGroup>,
    pub has_more: bool,
    pub pending: usize,
    pub failed: usize,
    pub paused: bool,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchGroup {
    // A project result has no thread. For independent threads project_id is null.
    pub project_id: Option<i64>,
    pub thread_id: Option<String>,
    pub archived: bool,
    pub title: String,
    pub title_match: Option<SearchExcerpt>,
    pub first: Option<SearchHit>,
    pub more_hits: bool,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchExcerpt {
    pub before: String,
    pub text: String,
    pub after: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub turn_id: String,
    pub item_id: String,
    pub attachment_index: Option<usize>,
    /// UTF-16 offsets into the fragment, independent of the clipped excerpt.
    pub start: usize,
    pub end: usize,
    // The two Markdown renderers insert different block/cell whitespace.
    // Also supply an offset in visible non-whitespace UTF-16 units.
    pub compact_start: usize,
    pub excerpt: SearchExcerpt,
}

#[derive(Debug, Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FindPage {
    pub total: usize,
    pub hits: Vec<SearchHit>,
}

#[derive(Clone, Copy, Debug, Deserialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SearchAction {
    Rebuild,
    Pause,
    Resume,
    Retry,
}

pub(crate) fn fold(value: &str) -> String {
    ComposingNormalizer::new_nfc()
        .normalize_iter(value.chars().flat_map(char::to_lowercase))
        .collect()
}

fn excerpt(display: &str, start: usize, end: usize) -> SearchExcerpt {
    let before = &display[..start];
    let after = &display[end..];
    let left = before
        .char_indices()
        .rev()
        .nth(40)
        .map(|(i, c)| i + c.len_utf8());
    let right = after.char_indices().nth(64).map(|(i, _)| i);
    SearchExcerpt {
        before: left.map_or_else(|| before.into(), |i| format!("…{}", &before[i..])),
        text: display[start..end].into(),
        after: right.map_or_else(|| after.into(), |i| format!("{}…", &after[..i])),
    }
}

// Only map offsets for hits on the requested page. Walk grapheme boundaries
// if normalization changed byte counts (NFD accents, expanding case maps).
fn original_range(display: &str, folded: &str, start: usize, end: usize) -> (usize, usize) {
    if display == folded || display.is_ascii() {
        return (start, end);
    }
    let mut offset = 0;
    let mut first = None;
    for (i, grapheme) in display.grapheme_indices(true) {
        offset += fold(grapheme).len();
        if offset > start {
            first.get_or_insert(i);
        }
        if offset >= end {
            return (first.unwrap_or(i), i + grapheme.len());
        }
    }
    (first.unwrap_or(0), display.len())
}

pub(crate) fn title_match(title: &str, needle: &str) -> Option<SearchExcerpt> {
    if needle.is_empty() {
        return None;
    }
    let folded = fold(title);
    let i = folded.find(needle)?;
    let (start, end) = original_range(title, &folded, i, i + needle.len());
    Some(excerpt(title, start, end))
}

pub(crate) struct SearchText<'a> {
    pub turn_id: &'a str,
    pub item_id: &'a str,
    pub attachment_index: Option<usize>,
    pub display: &'a str,
    pub folded: &'a str,
}

impl SearchText<'_> {
    pub fn collect_hits(&self, needle: &str, offset: usize, page: &mut FindPage, preview: bool) {
        for (i, _) in self.folded.match_indices(needle) {
            page.total += 1;
            if preview && page.total > 1 {
                break;
            }
            if page.total <= offset || page.hits.len() >= FIND_PAGE_SIZE {
                continue;
            }
            let (from, to) = original_range(self.display, self.folded, i, i + needle.len());
            let prefix = &self.display[..from];
            let start = prefix.encode_utf16().count();
            page.hits.push(SearchHit {
                turn_id: self.turn_id.into(),
                item_id: self.item_id.into(),
                attachment_index: self.attachment_index,
                start,
                end: start + self.display[from..to].encode_utf16().count(),
                compact_start: prefix
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .map(char::len_utf16)
                    .sum(),
                excerpt: excerpt(self.display, from, to),
            });
        }
    }
}
