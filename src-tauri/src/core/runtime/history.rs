use super::{RuntimeService, RuntimeState};
use crate::codex::protocol::{HistoryMode, ItemsView, Thread, Turn};
use crate::core::errors::CoreResult;
use crate::core::history::{HistorySnapshot, TurnBoundary, incomplete};
use crate::core::model::TimelineItemKind;

fn has_item_bodies(turn: &Turn) -> bool {
    turn.items
        .as_ref()
        .is_some_and(|items| items.iter().all(|item| item.body.has_body()))
}

// The UI replica flattens turns. Keep just their headers, including empty
// turns, so a read never has to infer completion from the last message.
pub(super) struct HistoryState {
    turns: Vec<TurnBoundary>,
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
            turns: Vec::new(),
            complete: true,
            gap: false,
        }
    }

    pub(super) fn from_thread(thread: &Thread) -> Self {
        Self {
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
            last.started_at_ms = header.started_at_ms.or(last.started_at_ms);
            last.completed_at_ms = header.completed_at_ms.or(last.completed_at_ms);
        } else {
            self.turns.push(header);
        }
    }
}

impl RuntimeState {
    pub(super) fn observed_inputs(&self, turn: &str) -> usize {
        self.items
            .iter()
            .filter(|item| {
                item.turn_id.as_deref() == Some(turn)
                    && matches!(item.kind, TimelineItemKind::UserMessage { .. })
            })
            .map(|item| item.id.as_str())
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    // Each acknowledged start and steer promises a distinct user item.
    // Codex compactions and empty historical turns have no such requirement.
    pub(super) fn missing_submitted_input(&self) -> bool {
        self.conversation_turn
            .as_ref()
            .is_some_and(|turn| self.observed_inputs(turn) < self.acknowledged_inputs)
    }

    fn capture(&self, id: &str) -> CoreResult<HistorySnapshot> {
        if self.missing_submitted_input() {
            return Err(incomplete("Waiting for acknowledged user input"));
        }
        HistorySnapshot::new(
            id,
            self.title.clone(),
            self.busy(),
            self.history.turns.clone(),
            self.items.clone(),
        )
    }
}

impl RuntimeService {
    pub(crate) async fn history_snapshot(&self, id: &str) -> CoreResult<Option<HistorySnapshot>> {
        let Some(runtime) = self.live_runtime(id).await else {
            return Ok(None);
        };
        let (live, active) = {
            let state = runtime.state.lock().await;
            if !state.history.gap && state.history.complete {
                return state.capture(id).map(Some);
            }
            if !state.busy() {
                return Ok(None);
            }
            let active = state
                .active_turn_id
                .clone()
                .ok_or_else(|| incomplete("No stable active turn"))?;
            if state.history.gap
                || state
                    .history
                    .turns
                    .last()
                    .is_none_or(|turn| turn.id != active)
            {
                return Err(incomplete("Incomplete live turn"));
            }
            (state.capture(id)?, active)
        };

        // A paginated runtime can have an unloaded prefix. Freeze the active
        // turn first, then use only persisted turns strictly before it.
        let saved = self.inner.engine.read_history(id).await?;
        saved.with_live_turn(live, &active).map(Some)
    }
}
