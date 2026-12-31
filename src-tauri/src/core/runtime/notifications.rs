use super::*;

impl RuntimeState {
    fn reply_preview(&self, turn_id: &str) -> Option<String> {
        self.items.iter().rev().find_map(|item| match &item.kind {
            TimelineItemKind::AssistantMessage { text }
                if item.turn_id.as_deref() == Some(turn_id)
                    && item.phase.as_deref() != Some("commentary")
                    && !text.trim().is_empty() =>
            {
                Some(text.chars().take(280).collect())
            }
            _ => None,
        })
    }
}

impl ThreadRuntime {
    pub(super) fn emit_notification(
        &self,
        state: &RuntimeState,
        kind: NotificationKind,
        body: String,
    ) {
        if self.read_only || self.closing.load(Ordering::SeqCst) {
            return;
        }
        self.event_sink.emit(CoreEvent::Notification {
            notification: AppNotification::new(
                &self.thread_id,
                state.title.as_deref(),
                kind,
                body,
                None,
            ),
        });
    }

    // Codex can report completion on either side of turn/completed. A late
    // report may name a previous turn while the next queue item is running.
    pub(super) fn observe_goal(
        &self,
        state: &mut RuntimeState,
        goal: Option<ThreadGoal>,
        turn_id: Option<&str>,
    ) {
        let completed = goal.as_ref().is_some_and(|g| g.status == "complete")
            && state.goal.as_ref().is_some_and(|g| g.status != "complete");
        state.goal = goal;
        if !completed {
            return;
        }
        if let Some(current) = state.conversation_turn.as_deref()
            && turn_id.is_none_or(|id| id == current)
        {
            state.goal_completion_turn = Some(current.to_owned());
        } else {
            self.notify_goal(state, turn_id);
        }
    }

    fn notify_goal(&self, state: &RuntimeState, turn_id: Option<&str>) {
        self.emit_notification(
            state,
            NotificationKind::GoalCompleted,
            turn_id
                .and_then(|id| state.reply_preview(id))
                .unwrap_or_else(|| "The goal was completed.".into()),
        );
    }

    // Both resync and the live stream pass here only after consuming the
    // conversation ID. Determine the outcome before advancing the queue.
    pub(super) fn notify_finished(&self, state: &mut RuntimeState, turn: &protocol::Turn) {
        let automatic_goal_turn = std::mem::take(&mut state.automatic_goal_turn);
        let goal_completed = state.goal_completion_turn.take().as_deref() == Some(&turn.id);
        match turn.status.as_str() {
            "failed" => {
                let reason = turn
                    .error
                    .as_ref()
                    .map(|e| e.message.as_str())
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or("The turn failed.");
                self.emit_notification(
                    state,
                    NotificationKind::TurnFailed,
                    reason.chars().take(280).collect(),
                );
                return;
            }
            "completed" => {}
            _ => return,
        }
        if goal_completed {
            self.notify_goal(state, Some(&turn.id));
            return;
        }
        if let Some(head) = state.queue.first()
            && (head.pause.is_none() || state.queued_turn)
        {
            return;
        }
        let (kind, fallback) = if state.queued_turn {
            (
                NotificationKind::QueueCompleted,
                "All queued messages finished.",
            )
        } else if automatic_goal_turn || state.goes_on_by_itself() {
            return;
        } else {
            (NotificationKind::TurnCompleted, "The turn finished.")
        };
        let body = state
            .reply_preview(&turn.id)
            .unwrap_or_else(|| fallback.into());
        self.emit_notification(state, kind, body);
    }
}
