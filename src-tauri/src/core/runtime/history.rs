use super::{RuntimeService, RuntimeState};
use crate::codex::protocol::{Thread, Turn};
use crate::core::errors::CoreResult;
use crate::core::history::{HistorySnapshot, TurnBoundary, incomplete};

// The UI replica flattens turns. Keep just their headers, including empty
// turns, so a read never has to infer completion from the last message.
pub(super) struct HistoryState {
    turns: Vec<TurnBoundary>,
    complete: bool,
    pub(super) gap: bool,
}

impl HistoryState {
    pub(super) fn fresh() -> Self {
        Self {
            turns: Vec::new(),
            complete: true,
            gap: false,
        }
    }

    pub(super) fn from_thread(thread: &Thread) -> Self {
        Self {
            turns: thread.turns.iter().map(TurnBoundary::from).collect(),
            complete: matches!(thread.history_mode.as_deref(), None | Some("legacy"))
                && thread
                    .turns
                    .iter()
                    .all(|t| matches!(t.items_view.as_deref(), None | Some("full"))),
            gap: false,
        }
    }

    pub(super) fn record(&mut self, turn: &Turn) {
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

impl RuntimeService {
    pub(crate) async fn history_snapshot(&self, id: &str) -> CoreResult<Option<HistorySnapshot>> {
        let Some(runtime) = self.live_runtime(id).await else {
            return Ok(None);
        };
        let (mut live, active) = {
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
        let mut saved = self.inner.engine.read_history(id).await?;
        let index = saved
            .turns
            .iter()
            .position(|t| t.id == active)
            .ok_or_else(|| incomplete("Active turn is not yet persisted"))?;
        saved.turns.truncate(index);
        let prefix: std::collections::HashSet<_> = saved.turns.iter().map(|t| &t.id).collect();
        saved
            .items
            .retain(|i| i.turn_id.as_ref().is_some_and(|id| prefix.contains(id)));
        saved.turns.push(
            live.turns
                .pop()
                .ok_or_else(|| incomplete("Missing active turn"))?,
        );
        saved.items.extend(
            live.items
                .into_iter()
                .filter(|i| i.turn_id.as_ref() == Some(&active)),
        );
        saved.captured_at_ms = live.captured_at_ms;
        saved.running = true;
        Ok(Some(saved))
    }
}
