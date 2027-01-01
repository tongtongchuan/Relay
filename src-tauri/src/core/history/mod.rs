//! An owned, ordered cut of the Relay timeline. Never includes drafts, queue,
//! permissions, pending requests or an app-server handle.
pub(crate) mod fragments;
mod resolved;
pub use fragments::{Fragment, FragmentKind, Role, TextSpan};
pub use resolved::{RequestCategory, RequestOutcome, ResolvedRequest};

use serde::{Deserialize, Serialize};
use specta::Type;

use super::catalog::fallback_title;
use super::errors::{CoreError, CoreResult, codes};
use super::model::{TimelineItem, TimelineItemKind};
use crate::codex::{mapping, protocol};
use std::collections::{HashMap, HashSet};

pub(crate) const TEMPORARY_PLAN_PREFIX: &str = "plan-";

pub(crate) fn temporary_plan_id(turn_id: &str) -> String {
    format!("{TEMPORARY_PLAN_PREFIX}{turn_id}")
}

pub(crate) fn incomplete(reason: &str) -> CoreError {
    CoreError::new(
        codes::HISTORY_INCOMPLETE,
        "Could not read the complete conversation",
    )
    .with_detail(reason)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TurnBoundary {
    pub id: String,
    pub status: String,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    /// The most recent turn/diff/updated replaces all earlier patches.
    /// An empty diff means no net changes, distinct from missing history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// Safe, read-only summaries of requests Relay saw resolved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolved: Vec<ResolvedRequest>,
}

impl TurnBoundary {
    pub(crate) fn has_details(&self) -> bool {
        self.diff.is_some() || !self.resolved.is_empty()
    }
}

// Neither thread/read nor a paged prefix includes aggregate diffs. Keep
// live resolutions too, including any that could not be written locally.
pub(crate) fn retain_live_details(turns: &mut [TurnBoundary], old: Vec<TurnBoundary>) {
    let mut previous: HashMap<_, _> = old
        .into_iter()
        .filter(TurnBoundary::has_details)
        .map(|t| (t.id, (t.diff, t.resolved)))
        .collect();
    for turn in turns {
        if let Some((diff, resolved)) = previous.remove(&turn.id) {
            turn.diff = diff;
            if !resolved.is_empty() {
                turn.resolved = resolved;
            }
        }
    }
}

impl From<&protocol::Turn> for TurnBoundary {
    fn from(turn: &protocol::Turn) -> Self {
        Self {
            id: turn.id.clone(),
            status: turn.status.clone(),
            started_at_ms: turn.started_at.and_then(|s| s.checked_mul(1000)),
            completed_at_ms: turn.completed_at.and_then(|s| s.checked_mul(1000)),
            duration_ms: turn.duration_ms,
            diff: None,
            resolved: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TimelineHistory {
    pub items: Vec<TimelineItem>,
    pub turns: Vec<TurnBoundary>,
}

impl From<HistorySnapshot> for TimelineHistory {
    fn from(history: HistorySnapshot) -> Self {
        Self {
            items: history.items,
            turns: history.turns,
        }
    }
}

#[derive(Debug)]
pub struct HistorySnapshot {
    pub thread_id: String,
    pub title: String,
    pub title_is_explicit: bool,
    pub captured_at_ms: i64,
    pub running: bool,
    // Keep even empty turns. An item's turn_id, not a timestamp, identifies its boundary.
    pub turns: Vec<TurnBoundary>,
    pub items: Vec<TimelineItem>,
}

impl HistorySnapshot {
    pub(crate) fn new(
        thread_id: &str,
        title: Option<String>,
        running: bool,
        turns: Vec<TurnBoundary>,
        items: Vec<TimelineItem>,
    ) -> CoreResult<Self> {
        let captured_at_ms = mapping::now_ms();
        let mut positions = HashMap::new();
        for (i, turn) in turns.iter().enumerate() {
            if turn.id.is_empty()
                || turn.status.is_empty()
                || positions.insert(&turn.id, i).is_some()
            {
                return Err(incomplete("Invalid turn boundary"));
            }
        }
        let mut seen = HashMap::new();
        let mut final_plans = HashSet::new();
        let mut ordered: Vec<TimelineItem> = Vec::with_capacity(items.len());
        let mut last = 0;
        for item in items {
            let Some(turn_id) = &item.turn_id else {
                if matches!(item.kind, TimelineItemKind::ContextCompaction) {
                    ordered.push(item);
                    continue;
                }
                return Err(incomplete("Missing turn ID"));
            };
            let position = *positions
                .get(turn_id)
                .ok_or_else(|| incomplete("Unknown turn"))?;
            if item.id.is_empty() || position < last {
                return Err(incomplete("Missing item ID or out-of-order turn"));
            }
            last = position;
            if matches!(item.kind, TimelineItemKind::Plan { .. })
                && item.id != temporary_plan_id(turn_id)
            {
                final_plans.insert(turn_id.clone());
            }
            // Two conflicting persisted versions cannot be ordered safely. Live
            // events have already been upserted under the runtime state lock.
            if !matches!(item.kind, TimelineItemKind::Unknown { .. }) {
                let index = *seen
                    .entry((position, item.id.clone()))
                    .or_insert(ordered.len());
                if index < ordered.len() {
                    if ordered[index] != item {
                        return Err(incomplete("Conflicting item versions"));
                    }
                    continue;
                }
            }
            ordered.push(item);
        }
        ordered.retain(|item| {
            !matches!(item.kind, TimelineItemKind::Plan { .. })
                || !item
                    .turn_id
                    .as_ref()
                    .is_some_and(|id| final_plans.contains(id) && item.id == temporary_plan_id(id))
        });
        let title = title.filter(|s| !s.trim().is_empty());
        let title_is_explicit = title.is_some();
        let title = title.unwrap_or_else(|| {
            ordered
                .iter()
                .find_map(|item| match &item.kind {
                    TimelineItemKind::UserMessage { text, .. } => Some(fallback_title(text)),
                    _ => None,
                })
                .unwrap_or_default()
        });
        Ok(Self {
            thread_id: thread_id.to_owned(),
            title,
            title_is_explicit,
            captured_at_ms,
            running,
            turns,
            items: ordered,
        })
    }

    /// Never append a newly persisted version of a streamed item to an
    /// earlier cut. Storage supplies only the prefix strictly before the cut.
    pub(crate) fn with_live_turn(mut self, mut live: Self, active: &str) -> CoreResult<Self> {
        let current = live
            .turns
            .pop()
            .filter(|t| t.id == active)
            .ok_or_else(|| incomplete("Missing active turn"))?;
        let index = self
            .turns
            .iter()
            .position(|t| t.id == active)
            .ok_or_else(|| incomplete("Active turn is not yet persisted"))?;
        // Never drop a persisted prompt while replacing the active turn with
        // the frozen version. A later storage read cannot date it to this cut.
        let input = |item: &&TimelineItem| {
            item.turn_id.as_deref() == Some(active)
                && matches!(item.kind, TimelineItemKind::UserMessage { .. })
        };
        let mut frozen = live.items.iter().filter(input);
        for stored in self.items.iter().filter(input) {
            if frozen
                .next()
                .is_none_or(|item| item.id != stored.id || item.kind != stored.kind)
            {
                return Err(incomplete("Active turn inputs changed during read"));
            }
        }
        self.turns.truncate(index);
        retain_live_details(&mut self.turns, live.turns);
        let prefix: HashSet<_> = self.turns.iter().map(|t| t.id.as_str()).collect();
        self.items
            .retain(|i| i.turn_id.as_deref().is_some_and(|id| prefix.contains(id)));
        self.turns.push(current);
        self.items.extend(
            live.items
                .into_iter()
                .filter(|i| i.turn_id.as_deref() == Some(active)),
        );
        self.captured_at_ms = live.captured_at_ms;
        self.running = true;
        self.title = live.title;
        self.title_is_explicit = live.title_is_explicit;
        Ok(self)
    }
}
