use std::collections::HashMap;

use super::{RuntimeService, RuntimeState};
use crate::codex::protocol::{HistoryMode, ItemsView, Thread, Turn};
use crate::core::errors::CoreResult;
use crate::core::history::{HistorySnapshot, TurnBoundary, incomplete};
use crate::core::model::{TimelineItem, TimelineItemKind};

fn has_item_bodies(turn: &Turn) -> bool {
    turn.items
        .as_ref()
        .is_some_and(|items| items.iter().all(|item| item.body.has_body()))
}

// The UI replica flattens turns. Keep just their headers, including empty
// turns, so a read never has to infer completion from the last message.
pub(super) struct HistoryState {
    pub(super) envelope_starts: HashMap<String, i64>,
    pub(super) turns: Vec<TurnBoundary>,
    complete: bool,
    pub(super) gap: bool,
}

impl HistoryState {
    pub(super) fn turn_start(&self, id: &str) -> i64 {
        self.turns
            .iter()
            .rev()
            .find(|turn| turn.id == id)
            .and_then(|turn| turn.started_at_ms)
            .unwrap_or_default()
    }

    pub(super) fn fresh() -> Self {
        Self {
            envelope_starts: HashMap::new(),
            turns: Vec::new(),
            complete: true,
            gap: false,
        }
    }

    pub(super) fn from_thread(thread: &Thread) -> Self {
        Self {
            envelope_starts: HashMap::new(),
            turns: thread.turns().iter().map(TurnBoundary::from).collect(),
            complete: thread.history_mode == HistoryMode::Legacy
                && thread.turns.is_some()
                && thread
                    .turns()
                    .iter()
                    .all(|t| t.items_view == ItemsView::Full && has_item_bodies(t)),
            // Even a full persisted read can omit deltas already shown in
            // an active turn. Re-check storage once that turn has ended.
            gap: thread
                .turns()
                .last()
                .is_some_and(|t| t.status == "inProgress"),
        }
    }

    // thread/read has no turn/diff/updated events or answered request
    // details. Keep the known data for turns that survived a resync.
    pub(super) fn retain_live_details(&mut self, old: &mut Self) {
        let mut previous: HashMap<_, _> = old
            .turns
            .iter_mut()
            .map(|turn| (turn.id.clone(), turn))
            .collect();
        for turn in &mut self.turns {
            if let Some(prior) = previous.remove(&turn.id) {
                turn.diff = prior.diff.take();
                turn.resolved = std::mem::take(&mut prior.resolved);
            }
        }
    }

    pub(super) fn record(&mut self, turn: &Turn) {
        if self.gap
            && self
                .turns
                .last()
                .is_some_and(|last| last.id != turn.id && last.status != "inProgress")
        {
            // The new turn is tracked from its first event. Page the older turns.
            self.complete = false;
            self.gap = false;
        }
        // A start acknowledgement can use notLoaded before item/started.
        // A display summary, however, cannot stand in for earlier events.
        if !has_item_bodies(turn)
            || matches!(turn.items_view, ItemsView::Summary | ItemsView::Unknown)
        {
            self.gap = true;
        }
        let header = TurnBoundary::from(turn);
        if let Some(last) = self.turns.last_mut().filter(|last| last.id == turn.id) {
            last.status = header.status;
            last.duration_ms = header.duration_ms.or(last.duration_ms);
            last.started_at_ms = header.started_at_ms.or(last.started_at_ms);
            last.completed_at_ms = header.completed_at_ms.or(last.completed_at_ms);
        } else {
            self.turns.push(header);
        }
    }
}

impl RuntimeState {
    // Upserts preserve arrival order. A full turn may supply a missing
    // input before a reply that has already streamed. Reorder only the
    // matching slots, keeping local items and their timestamps intact.
    pub(super) fn reconcile_order(&mut self, turn: &str, order: &HashMap<String, usize>) -> bool {
        let slots: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.turn_id.as_deref() == Some(turn))
            .filter_map(|(index, item)| order.get(&item.id).map(|&rank| (index, rank)))
            .collect();
        if slots.is_sorted_by_key(|&(_, rank)| rank) {
            return false;
        }
        let mut sorted: Vec<_> = slots
            .iter()
            .map(|&(index, rank)| (rank, self.items[index].clone()))
            .collect();
        sorted.sort_unstable_by_key(|(rank, _)| *rank);
        for ((index, _), (_, item)) in slots.into_iter().zip(sorted) {
            self.items[index] = item;
        }
        true
    }

    fn capture(&self, id: &str) -> CoreResult<HistorySnapshot> {
        HistorySnapshot::new(
            id,
            self.title.clone(),
            self.busy(),
            self.history.turns.clone(),
            self.items.clone(),
        )
    }
}

// Repeated notifications or overlapping pages cannot satisfy two sends.
pub(super) fn observed_inputs(items: &[TimelineItem], turn: &str) -> usize {
    items
        .iter()
        .filter(|item| {
            item.turn_id.as_deref() == Some(turn)
                && matches!(item.kind, TimelineItemKind::UserMessage { .. })
        })
        .map(|item| item.id.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len()
}

fn covers_inputs(items: &[TimelineItem], expected: &HashMap<String, usize>) -> bool {
    expected
        .iter()
        .all(|(turn, &n)| observed_inputs(items, turn) >= n)
}

pub(super) fn check_saved_inputs(
    snapshot: &HistorySnapshot,
    expected: &HashMap<String, usize>,
) -> CoreResult<()> {
    if !covers_inputs(&snapshot.items, expected) {
        return Err(incomplete(
            "Missing acknowledged user input in saved history",
        ));
    }
    Ok(())
}

impl RuntimeService {
    pub(crate) async fn search_is_running(&self, id: &str) -> bool {
        if let Some(runtime) = self.live_runtime(id).await {
            return runtime.state.lock().await.busy();
        }
        false
    }

    pub(crate) async fn history_snapshot(
        &self,
        id: &str,
        persisted_only: bool,
    ) -> CoreResult<HistorySnapshot> {
        let runtime = if persisted_only {
            None
        } else {
            self.live_runtime(id).await
        };
        // Freeze the input requirements under the same lock as the replica.
        // A steer acknowledged during paging belongs to a later snapshot.
        let (live, expected) = if let Some(runtime) = runtime {
            let state = runtime.state.lock().await;
            let expected = runtime.gate.acknowledged_inputs.lock().clone();
            // A reopened cache can still predate a missing steer. Try
            // storage again, preserving any newer turn frozen below.
            if !state.history.gap
                && state.history.complete
                && covers_inputs(&state.items, &expected)
            {
                return state.capture(id);
            }
            if !state.busy() {
                (None, expected)
            } else {
                let active = state
                    .active_turn_id
                    .clone()
                    .ok_or_else(|| incomplete("No stable active turn"))?;
                if expected
                    .get(&active)
                    .is_some_and(|&n| observed_inputs(&state.items, &active) < n)
                {
                    return Err(incomplete("Waiting for acknowledged user input"));
                }
                if state.history.gap
                    || state
                        .history
                        .turns
                        .last()
                        .is_none_or(|turn| turn.id != active)
                {
                    return Err(incomplete("Incomplete live turn"));
                }
                (Some((state.capture(id)?, active)), expected)
            }
        } else {
            let expected = self
                .inner
                .open_gates
                .lock()
                .get(id)
                .map(|gate| gate.acknowledged_inputs.lock().clone())
                .unwrap_or_default();
            (None, expected)
        };

        let saved = self.inner.engine.read_history(id).await?;
        let snapshot = match live {
            Some((cut, active)) => saved.with_live_turn(cut, &active)?,
            None => saved,
        };
        check_saved_inputs(&snapshot, &expected)?;
        Ok(snapshot)
    }
}
