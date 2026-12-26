use std::sync::atomic::Ordering;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::history::observed_inputs;
use super::independent::{FirstSubmission, unknown_turn};
use super::location::{refresh_location, validate_location};
use super::{
    COMMAND_TIMEOUT, PlanSupport, ResumeDefaults, RuntimeState, ThreadRuntime, default_model_name,
    ensure_plan_mode_available, is_compact, shutting_down_error,
};
use crate::codex::protocol::{
    self, TurnStartParams, TurnStartResponse, TurnSteerParams, TurnSteerResponse,
};
use crate::codex::transport::RequestFailure;
use crate::codex::{CodexCatalog, engine, mapping, presets};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::ThreadEvent;
use crate::core::model::{
    ApprovalPreset, Attachment, CodexDefaults, ConversationTarget, DeliveryIntent, FirstDelivery,
    QueuedMessage, ReferenceSnapshot, SendOutcome, ThreadLifecycleStatus, ThreadOptions,
};
use crate::core::references;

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

pub(super) fn receipt_error(error: CoreError) -> CoreError {
    CoreError::new(
        codes::DELIVERY_UNCERTAIN,
        "Check the conversation before resending",
    )
    .with_detail(error.to_string())
}

fn has_images(attachments: &[Attachment]) -> bool {
    attachments.iter().any(presets::is_image_attachment)
}

struct PreparedTurn {
    cwd: String,
    options: ThreadOptions,
    collaboration_mode: Option<protocol::CollaborationMode>,
    /// The model that Codex keeps from this turn on, if it is known.
    model: Option<String>,
    /// Every model that may get the message, see `goes_on_by_itself`.
    models: Vec<Option<String>>,
}

impl RuntimeState {
    pub(super) fn effective_model_settings(&self) -> (Option<String>, Option<String>) {
        let (model, thinking) = match &self.resumed_defaults {
            ResumeDefaults::Pending(defaults) => (&defaults.model, &defaults.thinking),
            ResumeDefaults::Unchanged => (&self.thread_model, &self.thread_reasoning_effort),
            ResumeDefaults::Retry => (&None, &None),
        };
        (
            self.options.model.clone().or_else(|| model.clone()),
            self.options.thinking.clone().or_else(|| thinking.clone()),
        )
    }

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

    /// With an active goal, Codex starts another turn as soon as one has ended, on the model
    /// that it keeps. It adds a message that arrives meanwhile to that turn, whichever model
    /// the message names. After a stop and in Plan mode it waits for the user.
    fn goes_on_by_itself(&self) -> bool {
        let goal_active = self
            .goal
            .as_ref()
            .is_some_and(|goal| goal.status == "active");
        goal_active && !self.last_interrupted && !self.plan_mode_active
    }

    // Only turn/start acknowledgements arm delivery. Compaction and restored
    // history cannot arm it. Live completion and resync consume the same id.
    pub(super) fn finish_conversation(
        &mut self,
        turn: &protocol::Turn,
        gate: &super::OpenGate,
    ) -> bool {
        if self.conversation_turn.as_deref() != Some(turn.id.as_str())
            || !matches!(turn.status.as_str(), "completed" | "interrupted" | "failed")
        {
            return false;
        }
        let mut inputs = gate.acknowledged_inputs.lock();
        if inputs
            .get(&turn.id)
            .is_some_and(|&n| observed_inputs(&self.items, &turn.id) < n)
        {
            self.history.gap = true;
        } else {
            inputs.remove(&turn.id);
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
        client_id: Option<uuid::Uuid>,
        references: &[ReferenceSnapshot],
    ) -> Result<T, RequestFailure> {
        // The public clientUserMessageId survives history paging and restart.
        // Persist first so lost acknowledgements still have a source link.
        if let Some(id) = client_id {
            self.store
                .record_references(&self.thread_id, &id.to_string(), references)
                .map_err(RequestFailure::Rejected)?;
        }
        let result = self
            .transport
            .request_with_outcome(method, params, Some(COMMAND_TIMEOUT))
            .await;
        if matches!(result, Err(RequestFailure::Rejected(_)))
            && let Some(id) = client_id
            && let Err(error) = self
                .store
                .remove_references(&self.thread_id, &id.to_string())
        {
            log::warn!("Could not discard rejected reference links: {error}");
        }
        serde_json::from_value(result?).map_err(|error| RequestFailure::Uncertain(error.into()))
    }

    /// Codex drops images for a model that reads text only, without telling anybody. Its
    /// own list decides at the moment of delivery: the page may not have the list yet, and
    /// the model can change while a message waits.
    async fn models_read_images(&self, models: &[Option<String>]) -> CoreResult<bool> {
        let list = engine::request_models(&self.transport, true).await?;
        Ok(models.iter().all(|model| {
            let entry = list.iter().find(|entry| match model {
                Some(model) => entry.id == *model || entry.model == *model,
                None => entry.is_default,
            });
            // Codex assumes the same for a model that it does not list.
            entry.is_none_or(|entry| entry.supports_images)
        }))
    }

    async fn require_images(
        &self,
        models: &[Option<String>],
        attachments: &[Attachment],
        refusal: &str,
    ) -> CoreResult<()> {
        if !has_images(attachments) || self.models_read_images(models).await? {
            return Ok(());
        }
        Err(CoreError::new(
            refusal,
            "The model for this message cannot read images",
        ))
    }

    // Resolve the revision under the same operation lock as completion and
    // queueing. A second request cannot deliver an already consumed revision.
    pub(super) async fn submit_draft(
        &self,
        revision: i64,
        intent: DeliveryIntent,
    ) -> CoreResult<SendOutcome> {
        if self.read_only {
            return Err(CoreError::new(
                codes::THREAD_READ_ONLY,
                "Sub-agent timelines are read-only",
            ));
        }
        let _guard = self.op.lock().await;
        let draft = self
            .store
            .get_draft(&ConversationTarget::session(&self.thread_id))?
            .filter(|draft| draft.revision == revision)
            .ok_or_else(|| CoreError::invalid_request("Draft changed before submission"))?;
        let text = draft.input.text.trim();
        let attachments = &draft.input.attachments;
        let references = &draft.input.references;
        if references.is_empty() {
            super::validate_message(text, attachments)?;
        }
        super::independent::validate_input(&draft.input)?;
        let outcome = match intent {
            DeliveryIntent::Send => {
                self.send_locked(text, attachments, references, Some(revision))
                    .await?
            }
            DeliveryIntent::Queue { expected_turn_id } => SendOutcome::Queued {
                item: self
                    .enqueue_locked(
                        text,
                        attachments,
                        references,
                        Some(&expected_turn_id),
                        Some(revision),
                    )
                    .await?,
            },
            DeliveryIntent::Steer { expected_turn_id } => {
                self.steer_locked(text, attachments, references, &expected_turn_id)
                    .await?;
                SendOutcome::Steered
            }
        };
        if !matches!(outcome, SendOutcome::Queued { .. }) {
            // The turn was accepted. Never report a storage failure as a rejection.
            self.store
                .clear_submitted_draft(&draft)
                .map_err(receipt_error)?;
        }
        Ok(outcome)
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
        self.send_locked(text, attachments, &[], None).await
    }

    async fn send_locked(
        &self,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
        revision: Option<i64>,
    ) -> CoreResult<SendOutcome> {
        self.check_active()?;
        if references.is_empty() && is_compact(text, attachments) {
            self.compact_locked().await?;
            return Ok(SendOutcome::Compacted);
        }
        if self.state.lock().await.busy() {
            let item = self
                .enqueue_locked(text, attachments, references, None, revision)
                .await?;
            return Ok(SendOutcome::Queued { item });
        }
        let message = references::compose(text, references)?;
        let turn_id = self
            .start_turn_locked(&message, attachments, references, None)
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
        self.steer_locked(text, attachments, &[], expected_turn_id)
            .await
    }

    async fn steer_locked(
        &self,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
        expected_turn_id: &str,
    ) -> CoreResult<()> {
        let text = references::compose(text, references)?;
        self.require_conversation(&text, attachments, Some(expected_turn_id))
            .await?;
        // A model chosen meanwhile applies to the next turn only.
        let models = self.state.lock().await.turn_models.clone();
        self.require_images(&models, attachments, codes::TURN_IMAGES_UNSUPPORTED)
            .await?;
        self.location_snapshot().checked_cwd()?;
        let client_user_message_id = (!references.is_empty()).then(uuid::Uuid::new_v4);
        let params = TurnSteerParams {
            client_user_message_id,
            thread_id: self.thread_id.clone(),
            input: presets::build_user_input(&text, attachments),
            expected_turn_id: expected_turn_id.to_owned(),
        };
        let response: TurnSteerResponse = self
            .submit(
                "turn/steer",
                serde_json::to_value(params)?,
                client_user_message_id,
                references,
            )
            .await
            .map_err(delivery_error)?;
        {
            // The op lock orders notifications after this acknowledgement.
            // Several steers may be accepted before the first user item arrives.
            let mut state = self.state.lock().await;
            let mut inputs = self.gate.acknowledged_inputs.lock();
            let expected = inputs.entry(expected_turn_id.to_owned()).or_default();
            *expected = (*expected).max(observed_inputs(&state.items, expected_turn_id)) + 1;
            if response.turn_id != expected_turn_id {
                state.history.gap = true;
            }
        }
        self.record_send()
    }

    fn record_send(&self) -> CoreResult<()> {
        self.store
            .touch_session_sent(&self.thread_id)
            .map_err(receipt_error)?;
        self.event_sink.sessions_changed(self.scope());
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
        self.enqueue_locked(text, attachments, &[], Some(expected_turn_id), None)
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
        self.check_active()?;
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
        references: &[ReferenceSnapshot],
        expected_turn_id: Option<&str>,
        revision: Option<i64>,
    ) -> CoreResult<QueuedMessage> {
        let message = references::compose(text, references)?;
        self.require_conversation(&message, attachments, expected_turn_id)
            .await?;
        let _queue = self.queue.lock().await;
        let item = self.store.enqueue_draft(
            &self.thread_id,
            text,
            attachments,
            references,
            mapping::now_ms(),
            revision,
        )?;
        self.event_sink.sessions_changed(self.scope());
        // A refresh failure after commit must not invite duplicate delivery.
        if let Err(error) = self.refresh_queue_locked().await {
            self.mark_error(&error).await;
        }
        Ok(item)
    }

    // Codex retains the last turn's model and effort if they are omitted.
    // Only fill a delivery copy so the session continues to inherit future changes.
    async fn apply_primary_defaults(
        &self,
        defaults: CodexDefaults,
        options: &mut ThreadOptions,
    ) -> CoreResult<()> {
        let pinned_model = options.model.is_some();
        let inherited_effort = options.thinking.is_none();
        options.model = options.model.take().or(defaults.model);
        options.thinking = options.thinking.take().or(defaults.thinking);
        if options.model.is_some()
            && options.thinking.is_some()
            && !(pinned_model && inherited_effort)
        {
            return Ok(());
        }
        let models = self.engine.list_models().await?;
        if options.model.is_none() {
            options.model = Some(default_model_name(&models)?);
        }
        if inherited_effort
            && let Some(model) = &options.model
            && let Some(entry) = models
                .iter()
                .find(|entry| &entry.id == model || &entry.model == model)
        {
            let supported = &entry.supported_reasoning_efforts;
            let supports = |effort: &str| {
                supported
                    .iter()
                    .any(|level| level.reasoning_effort == effort)
            };
            if !options.thinking.as_deref().is_some_and(supports) {
                options.thinking = if supports(&entry.default_reasoning_effort) {
                    Some(entry.default_reasoning_effort.clone())
                } else {
                    supported
                        .first()
                        .map(|level| level.reasoning_effort.clone())
                };
            }
        }
        Ok(())
    }

    async fn prepare_turn_locked(
        &self,
        plan_support: Option<PlanSupport>,
    ) -> CoreResult<PreparedTurn> {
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
        let current = self.location_snapshot();
        let state = self.state.lock().await;
        state.check_permissions(state.options.approval_preset)?;
        let roots_acknowledged = state.runtime_roots_acknowledged;
        let resumed_defaults = state.resumed_defaults.clone();
        let mut options = state.options.clone();
        let thread_model = state.thread_model.clone();
        let mut thread_reasoning_effort = state.thread_reasoning_effort.clone();
        let plan_mode_active = state.plan_mode_active;
        let goes_on = state.goes_on_by_itself();
        drop(state);
        let location =
            refresh_location(&self.store, &self.thread_id, &current, roots_acknowledged)?;
        let cwd = location.checked_cwd()?;
        let primary_changed = cwd != current.cwd;
        if primary_changed && options.approval_preset == ApprovalPreset::CodexDefault {
            // Omitting sandboxPolicy retains the previous primary's native
            // permissions. Retire the idle process before taking a queue claim.
            // The next open or retry must resume in the new primary.
            let error = CoreError::new(
                codes::PROJECT_REOPEN_REQUIRED,
                "The primary folder changed. Retry to reopen with its Codex permissions.",
            );
            self.mark_error(&error).await;
            self.closing.store(true, Ordering::SeqCst);
            self.transport.close().await;
            return Err(error);
        }
        if primary_changed || !matches!(resumed_defaults, ResumeDefaults::Unchanged) {
            if options.model.is_none() || options.thinking.is_none() {
                let defaults = match resumed_defaults {
                    ResumeDefaults::Pending(defaults) if !primary_changed => defaults,
                    _ => self.engine.read_defaults(cwd).await?,
                };
                self.apply_primary_defaults(defaults, &mut options).await?;
            }
            thread_reasoning_effort = None;
        }
        let mut model = options.model.clone().or(thread_model.clone());
        let mut collaboration_mode = None;
        if options.plan_mode || plan_mode_active {
            if options.plan_mode && plan_support.is_none() {
                ensure_plan_mode_available(&self.engine).await?;
            }
            let resolved = match model.filter(|id| !id.trim().is_empty()) {
                Some(id) => id,
                None => default_model_name(&self.engine.list_models().await?)?,
            };
            collaboration_mode = Some(presets::build_collaboration_mode(
                options.plan_mode,
                resolved.clone(),
                options.thinking.clone().or(thread_reasoning_effort),
            ));
            model = Some(resolved);
        }

        let mut models = vec![model.clone()];
        if goes_on {
            models.push(thread_model);
        }
        Ok(PreparedTurn {
            cwd: location.cwd,
            options,
            collaboration_mode,
            model,
            models,
        })
    }

    pub(super) async fn start_turn_locked(
        &self,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
        plan_support: Option<PlanSupport>,
    ) -> Result<String, RequestFailure> {
        let _options = self.gate.options.lock().await;
        let prepared = self
            .prepare_turn_locked(plan_support)
            .await
            .map_err(RequestFailure::Rejected)?;
        self.require_images(&prepared.models, attachments, codes::IMAGES_UNSUPPORTED)
            .await
            .map_err(RequestFailure::Rejected)?;
        // Queue drains call submit_turn_locked directly. Their send time was
        // committed with the queue entry, even if delivery takes much longer.
        let id = self
            .submit_turn_locked(prepared, text, attachments, references)
            .await?;
        self.record_send().map_err(RequestFailure::Uncertain)?;
        Ok(id)
    }

    async fn submit_turn_locked(
        &self,
        prepared: PreparedTurn,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
    ) -> Result<String, RequestFailure> {
        let PreparedTurn {
            cwd,
            options,
            collaboration_mode,
            model,
            models,
        } = prepared;
        let client_user_message_id = (!references.is_empty()).then(uuid::Uuid::new_v4);
        let input = presets::build_user_input(text, attachments);
        // Plan, model and queue checks can all yield to a settings save. Resolve
        // both root lists together at delivery, after the last lock acquisition.
        let (location, params) = {
            let mut state = self.state.lock().await;
            let location = refresh_location(
                &self.store,
                &self.thread_id,
                &self.location_snapshot(),
                state.runtime_roots_acknowledged,
            )
            .map_err(RequestFailure::Rejected)?;
            validate_location(&location).map_err(RequestFailure::Rejected)?;
            if location.cwd != cwd {
                // The model and image checks were for another primary. A
                // definite rejection releases a claimed queue batch for retry.
                return Err(RequestFailure::Rejected(CoreError::new(
                    codes::THREAD_NOT_READY,
                    "The primary folder changed while preparing the turn. Retry the message.",
                )));
            }
            let params = TurnStartParams {
                client_user_message_id,
                thread_id: self.thread_id.clone(),
                input,
                model: options.model,
                effort: options.thinking.clone(),
                approval: presets::turn_approval(
                    options.approval_preset,
                    &location.available_roots,
                ),
                collaboration_mode,
                cwd: Some(cwd),
                runtime_workspace_roots: Some(location.available_roots.clone()),
            };
            state.permissions_overridden |= params.approval.is_some();
            (
                location,
                serde_json::to_value(params)
                    .map_err(|error| RequestFailure::Rejected(error.into()))?,
            )
        };
        if self.closing.load(Ordering::SeqCst) {
            return Err(RequestFailure::Rejected(shutting_down_error()));
        }
        let response: TurnStartResponse = self
            .submit("turn/start", params, client_user_message_id, references)
            .await?;
        // Acknowledged work is delivered even if the runtime is closing.
        if !self.closing.load(Ordering::SeqCst) {
            {
                let mut state = self.state.lock().await;
                let mut current = self.location.write();
                let primary_changed = current.cwd != location.cwd;
                let update = location
                    .folder_revision
                    .filter(|revision| Some(*revision) != current.folder_revision)
                    .map(|folder_revision| ThreadEvent::ProjectLocationChanged {
                        cwd: location.cwd.clone(),
                        folder_revision,
                    });
                *current = location;
                drop(current);
                if let Some(event) = update {
                    self.emit_state_event(&mut state, event);
                }
                // Codex keeps this model until a turn names another one.
                state.thread_model = model;
                state.turn_models = models;
                if primary_changed || !matches!(state.resumed_defaults, ResumeDefaults::Unchanged) {
                    state.resumed_defaults = ResumeDefaults::Unchanged;
                    state.thread_reasoning_effort = options.thinking;
                    self.emit_options_changed(&mut state);
                }
            }
            self.record_turn_start_locked(&response.turn, Some(options.plan_mode))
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
            self.gate
                .acknowledged_inputs
                .lock()
                .insert(turn.id.clone(), 1);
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
        state.history.record(turn);
        for item in mapping::map_turn_items(turn) {
            self.upsert_item(&mut state, item);
        }
    }

    pub(super) async fn drain_queue_locked(&self) {
        if self.read_only || self.closing.load(Ordering::SeqCst) || self.state.lock().await.busy() {
            return;
        }
        if self.check_active().is_err() {
            return;
        }
        // Listing also retries cleanup of previously accepted messages.
        let waiting = match self.store.list_queue(&self.thread_id) {
            Ok(items) if items.iter().all(|item| item.delivery_uncertain) => return,
            Ok(items) => items,
            Err(error) => return self.mark_error(&error).await,
        };
        // Plan lookup can outlive this runtime. Do not leave a claim for a
        // reopened thread to mistake for uncertain delivery during that wait.
        let _options = self.gate.options.lock().await;
        let prepared = match self.prepare_turn_locked(None).await {
            Ok(prepared) => prepared,
            Err(error) => return self.mark_error(&error).await,
        };
        // Images wait for a model that reads them. Everything else goes ahead.
        let mut held: Vec<i64> = waiting
            .iter()
            .filter(|item| !item.delivery_uncertain && has_images(&item.attachments))
            .map(|item| item.id)
            .collect();
        let mut failure = None;
        if !held.is_empty() {
            match self.models_read_images(&prepared.models).await {
                Ok(true) => held.clear(),
                Ok(false) => {}
                Err(error) => failure = Some(error),
            }
        }
        let _queue = self.queue.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        self.state.lock().await.held_images.clone_from(&held);
        let batch = match self.store.claim_queue(&self.thread_id, &held) {
            Ok(Some(batch)) => batch,
            Ok(None) => {
                if let Err(error) = self.refresh_queue_locked().await {
                    self.mark_error(&error).await;
                }
                // With text going out, the end of its turn asks again.
                if let Some(error) = failure {
                    let message = format!("Queued images wait. Could not read the models: {error}");
                    let mut state = self.state.lock().await;
                    self.emit_state_event(
                        &mut state,
                        ThreadEvent::Notice {
                            message,
                            will_retry: false,
                        },
                    );
                }
                return;
            }
            Err(error) => return self.mark_error(&error).await,
        };
        // Commit the claim before crossing the process seam. A timeout, lost reply
        // or cancellation leaves a visible batch that cannot be auto-sent again.
        let result = match self
            .submit_turn_locked(
                prepared,
                &batch.input.text,
                &batch.input.attachments,
                &batch.input.references,
            )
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

    pub(super) async fn release_held_images(&self) {
        let _guard = self.op.lock().await;
        self.release_held_images_locked().await;
    }

    /// Tries again after something changed that held images may have waited for. A queue
    /// that was only restored from the store stays untouched.
    pub(super) async fn release_held_images_locked(&self) {
        // After an exit there is nothing to try, and the reason of the exit must stay.
        if !self.transport.is_closed() && !self.state.lock().await.held_images.is_empty() {
            self.drain_queue_locked().await;
        }
    }

    async fn refresh_queue_locked(&self) -> CoreResult<()> {
        let mut queue = self.store.list_queue(&self.thread_id)?;
        let mut state = self.state.lock().await;
        if self.closing.load(Ordering::SeqCst) {
            return Ok(());
        }
        state
            .held_images
            .retain(|id| queue.iter().any(|item| item.id == *id));
        for item in &mut queue {
            item.held_for_images = state.held_images.contains(&item.id);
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
        let message = references::compose(input.text.trim(), &input.references)?;
        self.store
            .transition_start(id, FirstDelivery::Created, FirstDelivery::Uncertain)?;
        match self
            .submit_turn_locked(prepared, &message, &input.attachments, &input.references)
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
