use super::*;
use crate::codex::protocol::ThreadGoalSetParams;

#[derive(PartialEq, Eq)]
pub(super) enum ForkGoal {
    Waiting,
    // Codex accepted the change. A later explicit edit can save the marker
    // if the workspace was temporarily unavailable.
    ActivatedInMemory,
    Released,
}

pub(super) struct DeferredGoal {
    created_at: i64,
    objective: String,
    user_requested: bool,
}

impl RuntimeState {
    pub(super) fn goal_continuation_deferred(&self) -> bool {
        self.fork_goal == ForkGoal::Waiting && self.goal_is_active()
    }
}

impl DeferredGoal {
    fn new(goal: &ThreadGoal, user_requested: bool) -> Self {
        Self {
            created_at: goal.created_at,
            objective: goal.objective.clone(),
            user_requested,
        }
    }
}

impl ThreadRuntime {
    pub(super) async fn update_goal_effort(
        &self,
        model: Option<String>,
        effort: Option<String>,
    ) -> CoreResult<()> {
        // Omitting effort keeps the previous override. Resolve a reset even
        // when the thread did not echo its inherited effort on resume.
        let effort = match effort {
            Some(effort) => effort,
            None => {
                let cwd = self.location_snapshot().cwd;
                let defaults =
                    ProcessCodexEngine::read_defaults_from(&self.transport, &cwd).await?;
                let mut options = ThreadOptions {
                    model,
                    ..Default::default()
                };
                self.apply_primary_defaults(defaults, &mut options).await?;
                options.thinking.ok_or_else(|| {
                    CoreError::new(codes::CODEX_UNAVAILABLE, "Unknown default reasoning effort")
                })?
            }
        };
        self.transport
            .request_value(
                "thread/settings/update",
                json!({ "threadId": self.thread_id, "effort": effort }),
                Some(COMMAND_TIMEOUT),
            )
            .await?;
        Ok(())
    }

    pub(super) fn emit_goal_changed(&self, state: &mut RuntimeState) {
        self.emit_state_event(
            state,
            ThreadEvent::GoalChanged {
                goal: state.goal.clone(),
                goal_continuation_deferred: state.goal_continuation_deferred(),
            },
        );
    }

    pub(super) fn acknowledge_fork_input(&self, state: &mut RuntimeState) {
        let deferred = state.goal_continuation_deferred();
        state.fork_goal = ForkGoal::Released;
        if deferred {
            self.emit_goal_changed(state);
        }
    }

    async fn write_goal_locked(&self, params: ThreadGoalSetParams) -> CoreResult<ThreadGoal> {
        self.check_active()?;
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let response: ThreadGoalSetResponse = self
            .transport
            .request(
                "thread/goal/set",
                serde_json::to_value(&params)?,
                Some(GOAL_TIMEOUT),
            )
            .await?;
        let goal = mapping::map_goal(response.goal);
        if goal.thread_id != self.thread_id
            || params
                .status
                .as_ref()
                .is_some_and(|status| *status != goal.status)
            || params
                .objective
                .as_ref()
                .is_some_and(|text| *text != goal.objective)
        {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Codex did not apply the requested goal change",
            ));
        }
        let mut state = self.state.lock().await;
        if state.fork_goal != ForkGoal::Released
            && params.origin.as_deref() == Some("user")
            && (params.objective.is_some() || goal.status == "active")
        {
            state.fork_goal = match self.store.record_fork_goal_activation(&self.thread_id) {
                Ok(()) => ForkGoal::Released,
                Err(error) => {
                    log::warn!("Could not save fork Goal activation: {error}");
                    ForkGoal::ActivatedInMemory
                }
            };
        }
        state.goal = Some(goal.clone());
        self.emit_goal_changed(&mut state);
        Ok(goal)
    }

    async fn change_status_locked(&self, paused: bool, user: bool) -> CoreResult<ThreadGoal> {
        let status = if paused { "paused" } else { "active" };
        self.write_goal_locked(ThreadGoalSetParams {
            thread_id: self.thread_id.clone(),
            origin: Some(if user { "user" } else { "automatic" }.into()),
            objective: None,
            status: Some(status.into()),
            token_budget: None,
        })
        .await
    }

    pub(super) async fn set_goal(&self, objective: &str) -> CoreResult<ThreadGoal> {
        let _guard = self.op.lock().await;
        let state = self.state.lock().await;
        let was_paused = state.goal.as_ref().is_some_and(|g| g.status == "paused");
        let queued = !state.queue.is_empty() || state.queued_turn;
        let resume = state.resume_goal.as_ref().map(|g| g.user_requested);
        drop(state);
        let mut params = goal_set_params(&self.thread_id, objective);
        params.status = Some(
            if was_paused || queued {
                "paused"
            } else {
                "active"
            }
            .into(),
        );
        let goal = self.write_goal_locked(params).await?;
        if queued && (!was_paused || resume.is_some()) {
            self.state.lock().await.resume_goal =
                Some(DeferredGoal::new(&goal, resume.unwrap_or(true)));
        }
        Ok(goal)
    }

    pub(super) async fn set_goal_paused(&self, paused: bool) -> CoreResult<()> {
        let _guard = self.op.lock().await;
        self.check_active()?;
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let mut state = self.state.lock().await;
        let goal = state
            .goal
            .as_ref()
            .filter(|goal| goal.status != "complete")
            .ok_or_else(|| CoreError::invalid_request("No unfinished goal"))?;
        if !paused && (!state.queue.is_empty() || state.queued_turn) {
            state.resume_goal = Some(DeferredGoal::new(goal, true));
            return Ok(());
        }
        drop(state);
        self.change_status_locked(paused, true).await?;
        self.state.lock().await.resume_goal = None;
        Ok(())
    }

    pub(super) async fn defer_goal_locked(&self) -> CoreResult<()> {
        if self
            .state
            .lock()
            .await
            .goal
            .as_ref()
            .is_none_or(|goal| goal.status != "active")
        {
            return Ok(());
        }
        let goal = self.change_status_locked(true, false).await?;
        self.state.lock().await.resume_goal = Some(DeferredGoal::new(&goal, false));
        Ok(())
    }

    pub(super) async fn restore_goal_locked(&self) -> CoreResult<()> {
        let Some(expected) = self.state.lock().await.resume_goal.take() else {
            return Ok(());
        };
        // An update/clear can already be in the event pipe behind the last
        // completion. Check Codex before activating the same paused goal.
        let current: ThreadGoalGetResponse = self
            .transport
            .request(
                "thread/goal/get",
                json!({"threadId":self.thread_id}),
                Some(GOAL_TIMEOUT),
            )
            .await?;
        if current.goal.is_some_and(|goal| {
            goal.status == "paused"
                && goal.created_at == expected.created_at
                && goal.objective == expected.objective
        }) {
            self.change_status_locked(false, expected.user_requested)
                .await?;
        }
        Ok(())
    }
}
