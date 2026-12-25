use std::sync::atomic::Ordering;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::independent::{FirstSubmission, unknown_turn};
use super::{
    COMMAND_TIMEOUT, PlanSupport, RuntimeState, ThreadRuntime, ensure_plan_mode_available,
    is_compact, resolve_collaboration_model, shutting_down_error,
};
use crate::codex::protocol::{
    self, TurnStartParams, TurnStartResponse, TurnSteerParams, TurnSteerResponse,
};
use crate::codex::transport::RequestFailure;
use crate::codex::{mapping, presets};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::ThreadEvent;
use crate::core::model::{
    ApprovalPreset, Attachment, FirstDelivery, QueuedMessage, SendOutcome, ThreadLifecycleStatus,
};

pub(super) fn delivery_error(failure: RequestFailure) -> CoreError {
    match failure {
        RequestFailure::Rejected(error) => error,
        RequestFailure::Uncertain(error) => CoreError::new(
            codes::DELIVERY_UNCERTAIN,
            "Delivery is uncertain. Check the conversation before resending.",
        )
        .with_detail(error.to_string()),
    }
}

impl RuntimeState {
    pub(super) fn check_permissions(&self, preset: ApprovalPreset) -> CoreResult<()> {
        // Omitting sandboxPolicy inherits an earlier override. A config/read
        // hint cannot certify that the live process reverted to its defaults.
        if preset == ApprovalPreset::CodexDefault && self.permissions_overridden {
            return Err(CoreError::new(
                codes::PERMISSIONS_RESET,
                "Cannot reset live Codex permissions. Choose an explicit preset before retrying.",
            ));
        }
        Ok(())
    }

    pub(super) fn busy(&self) -> bool {
        self.active_turn_id.is_some()
            || matches!(
                self.status,
                ThreadLifecycleStatus::Starting
                    | ThreadLifecycleStatus::Running
                    | ThreadLifecycleStatus::WaitingApproval
                    | ThreadLifecycleStatus::WaitingInput
            )
    }

    // Only turn/start acknowledgements arm delivery. Compaction and restored
    // history cannot arm it. Live completion and resync consume the same id.
    pub(super) fn finish_conversation(&mut self, turn: &protocol::Turn) -> bool {
        if self.conversation_turn.as_deref() != Some(turn.id.as_str())
            || !matches!(turn.status.as_str(), "completed" | "interrupted" | "failed")
        {
            return false;
        }
        self.conversation_turn = None;
        true
    }
}

impl ThreadRuntime {
    // A malformed reply, like a lost one, cannot prove that Codex rejected the work.
    async fn submit<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, RequestFailure> {
        let value = self
            .transport
            .request_with_outcome(method, params, Some(COMMAND_TIMEOUT))
            .await?;
        serde_json::from_value(value).map_err(|error| RequestFailure::Uncertain(error.into()))
    }

    pub(super) async fn send(
        &self,
        text: &str,
        attachments: &[Attachment],
    ) -> CoreResult<SendOutcome> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        if is_compact(text, attachments) {
            self.compact_locked().await?;
            return Ok(SendOutcome::Compacted);
        }
        if self.state.lock().await.busy() {
            let item = self.enqueue_locked(text, attachments, None).await?;
            return Ok(SendOutcome::Queued { item });
        }
        let turn_id = self
            .start_turn_locked(text, attachments, None)
            .await
            .map_err(delivery_error)?;
        Ok(SendOutcome::TurnStarted {
            turn_id: if turn_id.is_empty() {
                None
            } else {
                Some(turn_id)
            },
        })
    }

    pub(super) async fn steer(
        &self,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: &str,
    ) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        self.require_conversation(text, attachments, Some(expected_turn_id))
            .await?;
        self.location.checked_cwd()?;
        let params = TurnSteerParams {
            thread_id: self.thread_id.clone(),
            input: presets::build_user_input(text, attachments),
            expected_turn_id: expected_turn_id.to_owned(),
        };
        let _: TurnSteerResponse = self
            .submit("turn/steer", serde_json::to_value(params)?)
            .await
            .map_err(delivery_error)?;
        Ok(())
    }

    pub(super) async fn queue_add(
        &self,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: &str,
    ) -> CoreResult<QueuedMessage> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        self.enqueue_locked(text, attachments, Some(expected_turn_id))
            .await
    }

    pub(super) async fn queue_remove(&self, item_id: i64) -> CoreResult<()> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.queue.lock().await;
        let removed = self.store.remove_queue_item(&self.thread_id, item_id)?;
        if !removed {
            return Err(CoreError::invalid_request("Queued message was not found"));
        }
        self.refresh_queue_locked().await
    }

    async fn require_conversation(
        &self,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: Option<&str>,
    ) -> CoreResult<()> {
        if is_compact(text, attachments) {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Cannot queue or steer /compact",
            ));
        }
        let state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst)
            || state.active_turn_id.is_none()
            || state.active_turn_id != state.conversation_turn
            || expected_turn_id.is_some_and(|id| Some(id) != state.active_turn_id.as_deref())
        {
            return Err(CoreError::new(
                codes::THREAD_NOT_ACTIVE,
                "The selected conversation turn is no longer active",
            ));
        }
        Ok(())
    }

    async fn enqueue_locked(
        &self,
        text: &str,
        attachments: &[Attachment],
        expected_turn_id: Option<&str>,
    ) -> CoreResult<QueuedMessage> {
        self.require_conversation(text, attachments, expected_turn_id)
            .await?;
        let _queue = self.queue.lock().await;
        let item = self.store.enqueue_message(
            &self.thread_id,
            text,
            attachments,
            &[],
            mapping::now_ms(),
        )?;
        self.refresh_queue_locked().await?;
        Ok(item)
    }

    async fn prepare_turn_locked(
        &self,
        plan_support: Option<PlanSupport>,
    ) -> CoreResult<(TurnStartParams, bool)> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        if self.closing.load(Ordering::SeqCst) {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Thread runtime is closing",
            ));
        }
        let state_snapshot = {
            let state = self.state.lock().await;
            state.check_permissions(state.options.approval_preset)?;
            (
                state.options.clone(),
                state.thread_model.clone(),
                state.thread_reasoning_effort.clone(),
                state.plan_mode_active,
            )
        };
        let (options, thread_model, thread_reasoning_effort, plan_mode_active) = state_snapshot;
        let mut collaboration_mode = None;
        if options.plan_mode || plan_mode_active {
            if options.plan_mode && plan_support.is_none() {
                ensure_plan_mode_available(&self.engine).await?;
            }
            let model =
                resolve_collaboration_model(&self.engine, options.model.clone().or(thread_model))
                    .await?;
            collaboration_mode = Some(presets::build_collaboration_mode(
                options.plan_mode,
                model,
                options.thinking.clone().or(thread_reasoning_effort),
            ));
        }

        let params = TurnStartParams {
            thread_id: self.thread_id.clone(),
            input: Vec::new(),
            model: options.model.clone(),
            effort: options.thinking.clone(),
            approval: presets::turn_approval(options.approval_preset, &self.location.cwd),
            collaboration_mode,
            cwd: Some(self.location.cwd.clone()),
        };
        Ok((params, options.plan_mode))
    }

    pub(super) async fn start_turn_locked(
        &self,
        text: &str,
        attachments: &[Attachment],
        plan_support: Option<PlanSupport>,
    ) -> Result<String, RequestFailure> {
        let _options = self.gate.options.lock().await;
        let prepared = self
            .prepare_turn_locked(plan_support)
            .await
            .map_err(RequestFailure::Rejected)?;
        self.submit_turn_locked(prepared, text, attachments).await
    }

    async fn submit_turn_locked(
        &self,
        (mut params, plan_mode): (TurnStartParams, bool),
        text: &str,
        attachments: &[Attachment],
    ) -> Result<String, RequestFailure> {
        self.location
            .checked_cwd()
            .map_err(RequestFailure::Rejected)?;
        params.input = presets::build_user_input(text, attachments);
        if params.approval.is_some() {
            self.state.lock().await.permissions_overridden = true;
        }
        let params =
            serde_json::to_value(params).map_err(|error| RequestFailure::Rejected(error.into()))?;
        if self.closing.load(Ordering::SeqCst) {
            return Err(RequestFailure::Rejected(shutting_down_error()));
        }
        let response: TurnStartResponse = self.submit("turn/start", params).await?;
        // Acknowledged work is delivered even if the runtime is closing.
        if !self.closing.load(Ordering::SeqCst) {
            self.record_turn_start_locked(&response.turn, Some(plan_mode))
                .await;
        }
        Ok(response.turn.id)
    }

    // The notification may follow an acknowledgement or describe a Codex-initiated
    // turn (e.g. compaction). Only our own acknowledged start can release a batch.
    pub(super) async fn record_turn_start_locked(
        &self,
        turn: &protocol::Turn,
        submitted_plan_mode: Option<bool>,
    ) {
        let mut state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        let id = (!turn.id.is_empty()).then(|| turn.id.clone());
        if let Some(plan_mode) = submitted_plan_mode {
            state.plan_mode_active = plan_mode;
            state.conversation_turn = id.clone();
        } else if state.active_turn_id.is_some() && state.active_turn_id != id {
            return;
        }
        // A matching notification may include more items after the acknowledgement.
        // It must not undo a pending approval that arrived in between.
        if submitted_plan_mode.is_some() || state.active_turn_id.is_none() {
            state.last_interrupted = false;
            state.last_error = None;
            self.set_status(&mut state, ThreadLifecycleStatus::Running, id, None);
        }
        for item in mapping::map_turn_items(turn) {
            self.upsert_item(&mut state, item);
        }
    }

    pub(super) async fn drain_queue_locked(&self) {
        if self.read_only || self.closing.load(Ordering::SeqCst) || self.state.lock().await.busy() {
            return;
        }
        // Listing also retries cleanup of previously accepted messages.
        match self.store.list_queue(&self.thread_id) {
            Ok(items) if items.iter().all(|item| item.delivery_uncertain) => return,
            Err(error) => return self.mark_error(&error).await,
            _ => {}
        }
        // Plan lookup can outlive this runtime. Do not leave a claim for a
        // reopened thread to mistake for uncertain delivery during that wait.
        let _options = self.gate.options.lock().await;
        let prepared = match self.prepare_turn_locked(None).await {
            Ok(prepared) => prepared,
            Err(error) => return self.mark_error(&error).await,
        };
        let _queue = self.queue.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        let batch = match self.store.claim_queue(&self.thread_id) {
            Ok(Some(batch)) => batch,
            Ok(None) => return,
            Err(error) => return self.mark_error(&error).await,
        };
        // Commit the claim before crossing the process seam. A timeout, lost reply
        // or cancellation leaves a visible batch that cannot be auto-sent again.
        let result = match self
            .submit_turn_locked(prepared, &batch.text, &batch.attachments)
            .await
        {
            Ok(_) => self.store.acknowledge_queue(batch),
            Err(RequestFailure::Rejected(error)) => self.store.release_queue(batch).and(Err(error)),
            Err(failure @ RequestFailure::Uncertain(_)) => Err(delivery_error(failure)),
        };
        // Settle claims even during shutdown, but only the current runtime
        // may publish errors and queue changes.
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        if let Err(error) = result {
            self.mark_error(&error).await;
        }
        if let Err(error) = self.refresh_queue_locked().await {
            self.mark_error(&error).await;
        }
    }

    async fn refresh_queue_locked(&self) -> CoreResult<()> {
        let queue = self.store.list_queue(&self.thread_id)?;
        let mut state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return Ok(());
        }
        state.queue = queue.clone();
        self.emit_state_event(&mut state, ThreadEvent::QueueChanged { items: queue });
        Ok(())
    }
}

impl ThreadRuntime {
    pub(super) async fn start_first_turn(&self, submission: FirstSubmission) -> CoreResult<()> {
        let _options = self.gate.options.lock().await;
        let FirstSubmission {
            draft,
            app_default,
            plan,
        } = submission;
        let input = &draft.input;
        let id = input.required_submission_id()?;
        let current = self.state.lock().await.options.clone();
        // An existing-session edit may have completed during model/Plan preflight.
        // Resolve inheritance only after acquiring the same lock as that edit.
        let requested = input
            .options
            .resolve(app_default, Some(current.approval_preset));
        if current != requested || input.options.approval_preset.is_some() {
            self.set_options(requested, Some(&draft)).await?;
        }
        let prepared = self.prepare_turn_locked(plan).await?;
        self.store
            .transition_start(id, FirstDelivery::Created, FirstDelivery::Uncertain)?;
        match self
            .submit_turn_locked(prepared, input.text.trim(), &input.attachments)
            .await
        {
            Ok(_) => self
                .store
                .accept_first_turn(id, draft.revision)
                .map_err(|_| unknown_turn()),
            Err(RequestFailure::Rejected(error)) => {
                self.store.transition_start(
                    id,
                    FirstDelivery::Uncertain,
                    FirstDelivery::Created,
                )?;
                Err(error)
            }
            Err(failure) => Err(delivery_error(failure)),
        }
    }
}
