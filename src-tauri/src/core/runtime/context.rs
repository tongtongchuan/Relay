use super::{RuntimeState, ThreadRuntime};
use crate::codex::inspection::context_usage;
use crate::core::events::ThreadEvent;
use crate::core::model::{ContextSource, ContextUsage, Session, TimelineItemKind, TurnUsage};
use crate::store::Store;
use serde_json::Value;

#[derive(Default)]
pub(super) struct ContextState {
    latest: Option<TurnUsage>,
    // A notification queued by thread/resume belongs to saved history. Only
    // the resumed turn may supply it, and never after a new live reading.
    replay_turn: Option<String>,
}

impl ContextState {
    pub(super) fn usage(&self) -> Option<ContextUsage> {
        self.latest.as_ref().map(|reading| reading.usage)
    }
}

pub(super) fn cached(store: &Store, thread_id: &str) -> Option<TurnUsage> {
    store.context_usage(thread_id).unwrap_or_else(|error| {
        log::warn!("Could not read context usage: {error}");
        None
    })
}

impl RuntimeState {
    pub(super) fn restore_context(&mut self, store: &Store, session: &Session) {
        self.context.latest = cached(store, &session.thread_id);
        self.reconcile_context(store, &session.thread_id);
        // Forks can include all the parent's turns. Their usage was observed
        // for a different thread, even if Codex replays it on the fork.
        if !session.is_fork_without_input() {
            self.context.replay_turn = self.history.turns.last().map(|turn| turn.id.clone());
        }
    }

    // A later turn can end without reporting usage. The earlier reading is
    // still useful as history unless it was reverted or followed by compaction.
    pub(super) fn reconcile_context(&mut self, store: &Store, thread_id: &str) {
        let Some(reading) = &self.context.latest else {
            return;
        };
        if self.active_turn_id.as_ref() == Some(&reading.turn_id) {
            return; // Saved history can lag an active turn.
        }
        let compacted = self
            .items
            .iter()
            .rev()
            .find(|item| matches!(item.kind, TimelineItemKind::ContextCompaction))
            .and_then(|item| item.turn_id.as_ref());
        for turn in self.history.turns.iter().rev() {
            if turn.id == reading.turn_id {
                return;
            }
            if Some(&turn.id) == compacted {
                break;
            }
        }
        // A paginated read may omit the measured turn. Absence from this
        // page alone says nothing about whether that turn was reverted.
        if compacted.is_none() && !self.history.complete {
            return;
        }
        self.context = ContextState::default();
        if let Err(error) = store.set_context_usage(thread_id, None) {
            log::warn!("Could not clear context usage: {error}");
        }
    }
}

impl ThreadRuntime {
    pub(super) fn begin_context_turn(&self, state: &mut RuntimeState, turn_id: &str) {
        state.context.replay_turn = None;
        if let Some(reading) = &mut state.context.latest
            && reading.turn_id != turn_id
            && reading.usage.source == ContextSource::Live
        {
            reading.usage.source = ContextSource::Historical;
            let usage = Some(reading.usage);
            self.emit_state_event(state, ThreadEvent::ContextUsageChanged { usage });
        }
    }

    pub(super) async fn observe_context(&self, params: &Value) {
        if self.read_only || params["threadId"].as_str() != Some(&self.thread_id) {
            return;
        }
        let Some(turn_id) = params["turnId"].as_str().filter(|id| !id.is_empty()) else {
            return;
        };
        let mut state = self.state.lock().await;
        let source = if state.active_turn_id.as_deref() == Some(turn_id) {
            ContextSource::Live
        } else if state
            .synced_completion
            .as_ref()
            .is_some_and(|sync| sync.id == turn_id)
        {
            if state.active_turn_id.is_some() {
                ContextSource::Historical
            } else {
                ContextSource::Live
            }
        } else if state.active_turn_id.is_none()
            && state.context.replay_turn.as_deref() == Some(turn_id)
        {
            ContextSource::Historical
        } else {
            return;
        };
        let Some(usage) = context_usage(params, source) else {
            return;
        };
        self.update_context(
            &mut state,
            Some(TurnUsage {
                turn_id: turn_id.into(),
                usage,
            }),
        );
    }

    pub(super) fn update_context(&self, state: &mut RuntimeState, reading: Option<TurnUsage>) {
        state.context.replay_turn = None;
        if state.context.latest == reading {
            return;
        }
        if let Err(error) = self
            .store
            .set_context_usage(&self.thread_id, reading.as_ref())
        {
            log::warn!("Could not save context usage: {error}");
        }
        state.context.latest = reading;
        let usage = state.context.usage();
        self.emit_state_event(state, ThreadEvent::ContextUsageChanged { usage });
    }
}
