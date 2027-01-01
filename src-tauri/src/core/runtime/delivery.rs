use std::sync::atomic::Ordering;

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::history::observed_inputs;
use super::independent::FirstSubmission;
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
use crate::core::events::{NotificationKind, ThreadEvent};
use crate::core::model::{
    ApprovalPreset, Attachment, CodexDefaults, ConversationTarget, DeliveryIntent, DeliveryReceipt,
    DraftInput, QueueContext, QueuePause, QueuedMessage, ReceiptAction, ReceiptOutcome,
    ReferenceSnapshot, SendOutcome, SessionLocation, SubmissionId, ThreadLifecycleStatus,
    ThreadOptions, TimelineItemKind,
};
use crate::core::references;
use crate::store::DeliveryResolution;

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

#[derive(Default)]
pub(super) struct Source {
    revision: Option<i64>,
    first: Option<SubmissionId>,
    queue_id: Option<i64>,
    retry: Option<String>,
}

impl Source {
    pub(super) fn draft(revision: Option<i64>) -> Self {
        Self {
            revision,
            ..Self::default()
        }
    }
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
    pub(super) fn effective_model_settings(
        &self,
        options: &ThreadOptions,
    ) -> (Option<String>, Option<String>) {
        let (model, thinking) = match &self.resumed_defaults {
            ResumeDefaults::Pending(defaults) => (&defaults.model, &defaults.thinking),
            ResumeDefaults::Unchanged => (&self.thread_model, &self.thread_reasoning_effort),
            ResumeDefaults::Retry => (&None, &None),
        };
        (
            options.model.clone().or_else(|| model.clone()),
            options.thinking.clone().or_else(|| thinking.clone()),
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

    // Between automatic Goal turns there may be no active turn id yet.
    // Keep delivery's narrower busy() predicate separate for queue handling.
    pub(super) fn busy_for_edits(&self) -> bool {
        self.busy()
            || !self.pending.is_empty()
            || (self.status == ThreadLifecycleStatus::Idle && self.goes_on_by_itself())
    }

    pub(super) fn goal_is_active(&self) -> bool {
        self.goal
            .as_ref()
            .is_some_and(|goal| goal.status == "active")
    }

    /// With an active goal, Codex starts another turn as soon as one has ended, on the model
    /// that it keeps. It adds a message that arrives meanwhile to that turn, whichever model
    /// the message names. After a stop and in Plan mode it waits for the user.
    pub(super) fn goes_on_by_itself(&self) -> bool {
        self.goal_is_active()
            && self.fork_goal != super::goal::ForkGoal::Waiting
            && !self.last_interrupted
            && !self.plan_mode_active
    }

    // Only the current conversation or goal turn arms delivery. A live
    // completion and a resync consume the same ID exactly once.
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
        client_id: uuid::Uuid,
        source: Source,
        references: &[ReferenceSnapshot],
    ) -> Result<T, RequestFailure> {
        // The public clientUserMessageId survives history paging and restart.
        // Persist first so lost acknowledgements still have a source link.
        let receipt = DeliveryReceipt {
            thread_id: self.thread_id.clone(),
            client_id: client_id.to_string(),
            queue_id: source.queue_id,
            revision: source.revision,
        };
        self.store
            .begin_delivery(
                &receipt,
                source.first,
                source.retry.as_deref(),
                mapping::now_ms(),
            )
            .map_err(RequestFailure::Rejected)?;
        if !references.is_empty() {
            self.store
                .record_references(&self.thread_id, &receipt.client_id, references)
                .inspect_err(|_| {
                    let _ = self
                        .store
                        .finish_delivery(&receipt, DeliveryResolution::Released);
                })
                .map_err(RequestFailure::Rejected)?;
        }
        let result = self
            .transport
            .request_with_outcome(method, params, Some(COMMAND_TIMEOUT))
            .await;
        if matches!(result, Err(RequestFailure::Rejected(_)))
            && !references.is_empty()
            && let Err(error) = self
                .store
                .remove_references(&self.thread_id, &receipt.client_id)
        {
            log::warn!("Could not discard rejected reference links: {error}");
        }
        let outcome = result.and_then(|value| {
            serde_json::from_value(value).map_err(|error| RequestFailure::Uncertain(error.into()))
        });
        match &outcome {
            Ok(_) => self
                .store
                .finish_delivery(&receipt, DeliveryResolution::Delivered)
                .map_err(RequestFailure::Uncertain)?,
            Err(RequestFailure::Rejected(_)) => self
                .store
                .finish_delivery(&receipt, DeliveryResolution::Released)
                .map_err(RequestFailure::Uncertain)?,
            Err(RequestFailure::Uncertain(_)) => {}
        }
        outcome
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
        self.store.check_unsent(revision)?;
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
                self.steer_locked(
                    text,
                    attachments,
                    references,
                    &expected_turn_id,
                    Some(revision),
                )
                .await?;
                SendOutcome::Steered
            }
        };
        if matches!(outcome, SendOutcome::Compacted) {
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
            .start_turn_locked(
                &message,
                attachments,
                references,
                None,
                Source::draft(revision),
            )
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
        self.steer_locked(text, attachments, &[], expected_turn_id, None)
            .await
    }

    async fn steer_locked(
        &self,
        text: &str,
        attachments: &[Attachment],
        references: &[ReferenceSnapshot],
        expected_turn_id: &str,
        revision: Option<i64>,
    ) -> CoreResult<()> {
        let text = references::compose(text, references)?;
        self.require_conversation(&text, attachments, Some(expected_turn_id))
            .await?;
        // A model chosen meanwhile applies to the next turn only.
        let models = self.state.lock().await.turn_models.clone();
        self.require_images(&models, attachments, codes::TURN_IMAGES_UNSUPPORTED)
            .await?;
        self.location_snapshot().checked_cwd()?;
        let client_user_message_id = uuid::Uuid::new_v4();
        let mut input = presets::build_user_input(&text, attachments);
        let cwd = self.location_snapshot().cwd;
        crate::codex::inspection::append_skills(&mut input, &self.transport, &cwd, &text).await;
        let params = TurnSteerParams {
            client_user_message_id: Some(client_user_message_id),
            thread_id: self.thread_id.clone(),
            input,
            expected_turn_id: expected_turn_id.to_owned(),
        };
        let response: TurnSteerResponse = self
            .submit(
                "turn/steer",
                serde_json::to_value(params)?,
                client_user_message_id,
                Source::draft(revision),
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
        if let Err(error) = self.defer_goal_locked().await {
            if let Err(storage) = self
                .store
                .pause_queue(&self.thread_id, &QueuePause::Blocked)
            {
                log::warn!("Could not pause the queue: {storage}");
            }
            let mut state = self.state.lock().await;
            self.emit_state_event(
                &mut state,
                ThreadEvent::Notice {
                    message: error.to_string(),
                    will_retry: false,
                },
            );
        }
        // A refresh failure after commit must not invite duplicate delivery.
        if let Err(error) = self.refresh_queue_locked().await {
            self.mark_error(&error).await;
        }
        Ok(item)
    }

    // Codex retains the last turn's model and effort if they are omitted.
    // Only fill a delivery copy so the session continues to inherit future changes.
    pub(super) async fn apply_primary_defaults(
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
            self.pause_queue(QueuePause::Blocked).await?;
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
        source: Source,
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
        let (input, location) = self
            .turn_input(&prepared.cwd, text, attachments)
            .await
            .map_err(RequestFailure::Rejected)?;
        let id = self
            .submit_turn_locked(prepared, input, location, references, source)
            .await?;
        self.event_sink.sessions_changed(self.scope());
        Ok(id)
    }

    // Lookups may yield while a workspace folder goes offline or returns.
    // Confirm and submit the same set of roots after completing those lookups.
    async fn turn_input(
        &self,
        cwd: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> CoreResult<(Vec<protocol::UserInput>, SessionLocation)> {
        let mut input = presets::build_user_input(text, attachments);
        crate::codex::inspection::append_skills(&mut input, &self.transport, cwd, text).await;
        let location = refresh_location(
            &self.store,
            &self.thread_id,
            &self.location_snapshot(),
            self.state.lock().await.runtime_roots_acknowledged,
        )?;
        validate_location(&location)?;
        Ok((input, location))
    }

    async fn submit_turn_locked(
        &self,
        prepared: PreparedTurn,
        input: Vec<protocol::UserInput>,
        location: SessionLocation,
        references: &[ReferenceSnapshot],
        source: Source,
    ) -> Result<String, RequestFailure> {
        let PreparedTurn {
            cwd,
            options,
            collaboration_mode,
            model,
            models,
        } = prepared;
        let client_user_message_id = source.first.unwrap_or_else(uuid::Uuid::new_v4);
        let params = {
            let mut state = self.state.lock().await;
            if location.cwd != cwd {
                // The model and image checks were for another primary. A
                // definite rejection leaves the message in the queue.
                return Err(RequestFailure::Rejected(CoreError::new(
                    codes::THREAD_NOT_READY,
                    "The primary folder changed while preparing the turn. Retry the message.",
                )));
            }
            let params = TurnStartParams {
                client_user_message_id: Some(client_user_message_id),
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
            serde_json::to_value(params).map_err(|error| RequestFailure::Rejected(error.into()))?
        };
        if self.closing.load(Ordering::SeqCst) {
            return Err(RequestFailure::Rejected(shutting_down_error()));
        }
        let response: TurnStartResponse = self
            .submit(
                "turn/start",
                params,
                client_user_message_id,
                source,
                references,
            )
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
    // turn. Goal turns may receive a queue, compactions may not.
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
            // Only an acknowledged input releases the inherited Goal. A
            // compaction can also produce turn/started without user input.
            self.acknowledge_fork_input(&mut state);
            state.automatic_goal_turn = false;
            state.plan_mode_active = plan_mode;
            state.conversation_turn = id.clone();
            self.gate
                .acknowledged_inputs
                .lock()
                .insert(turn.id.clone(), 1);
        } else if state.active_turn_id.is_some() && state.active_turn_id != id {
            return;
        }
        // An already-running Codex goal may finish naturally before the
        // queue starts. Do not grant that right to unrelated compactions.
        if submitted_plan_mode.is_none()
            && state.goes_on_by_itself()
            && state.conversation_turn.is_none()
        {
            state.automatic_goal_turn = true;
            state.conversation_turn = id.clone();
            state.turn_models = vec![state.thread_model.clone()];
        }
        // A matching notification may include more items after the acknowledgement.
        // It must not undo a pending approval that arrived in between.
        if submitted_plan_mode.is_some() || state.active_turn_id.is_none() {
            state.last_interrupted = false;
            state.last_error = None;
            self.set_status(&mut state, ThreadLifecycleStatus::Running, id, None);
        }
        // The next queued turn can be acknowledged before the event loop
        // reaches the previous turn's last notifications. Only the ordered
        // turn/started notification tells us that those events have passed.
        if submitted_plan_mode.is_none() {
            state.synced_completion = None;
        }
        self.begin_context_turn(&mut state, &turn.id);
        state.history.record(turn);
        for item in mapping::map_turn_items(turn) {
            self.upsert_item(&mut state, item);
        }
    }

    pub(super) async fn refresh_queue_locked(&self) -> CoreResult<()> {
        let queue = self.store.list_queue(&self.thread_id)?;
        let mut state = self.state.lock().await;
        if !self.closing.load(Ordering::SeqCst) && state.queue != queue {
            state.queue = queue.clone();
            self.emit_state_event(&mut state, ThreadEvent::QueueChanged { items: queue });
        }
        Ok(())
    }

    pub(super) async fn pause_queue(&self, reason: QueuePause) -> CoreResult<()> {
        let _queue = self.queue.lock().await;
        {
            let mut state = self.state.lock().await;
            if reason != QueuePause::Manual {
                state.resume_goal = None;
            }
            if state.queue.is_empty() {
                return Ok(());
            }
        }
        self.store.pause_queue(&self.thread_id, &reason)?;
        self.refresh_queue_locked().await
    }

    pub(super) async fn resume_queue(&self, confirmed: Option<QueueContext>) -> CoreResult<()> {
        let _op = self.op.lock().await;
        self.check_active()?;
        {
            let _queue = self.queue.lock().await;
            let state = self.state.lock().await;
            let Some(head) = state.queue.first() else {
                return Ok(());
            };
            if head.delivery_uncertain {
                return Err(super::independent::unknown_turn());
            }
            if head.pause.is_none() {
                return Ok(());
            }
            drop(state);
            self.defer_goal_locked().await?;
            self.store
                .resume_queue(&self.thread_id, confirmed.as_ref())?;
            self.refresh_queue_locked().await?;
        }
        self.drain_queue_locked().await;
        Ok(())
    }

    pub(super) async fn finish_delivery_locked(&self, status: &str) {
        self.state.lock().await.queued_turn = false;
        match status {
            "completed" => self.drain_queue_locked().await,
            _ => {
                let reason = if status == "interrupted" {
                    QueuePause::Stopped
                } else {
                    QueuePause::Failed
                };
                if let Err(error) = self.pause_queue(reason).await {
                    self.mark_error(&error).await;
                }
            }
        }
    }

    async fn drain_queue_locked(&self) {
        let state = self.state.lock().await;
        if self.read_only || self.closing.load(Ordering::SeqCst) || state.busy() {
            return;
        }
        if state.queue.is_empty() {
            drop(state);
            if let Err(error) = self.restore_goal_locked().await {
                self.mark_error(&error).await;
            }
            return;
        }
        if state.queue[0].pause.is_some() {
            return;
        }
        drop(state);
        if let Err(error) = self.deliver_head_locked().await {
            if self.closing.load(Ordering::SeqCst) {
                return;
            }
            let reason = match error.code.as_str() {
                codes::IMAGES_UNSUPPORTED => QueuePause::Images,
                codes::DELIVERY_UNCERTAIN => QueuePause::Uncertain,
                _ => QueuePause::Blocked,
            };
            if let Err(storage) = self.pause_queue(reason).await {
                log::warn!("Could not pause the queue: {storage}");
            }
            self.mark_error(&error).await;
            let state = self.state.lock().await;
            self.emit_notification(&state, NotificationKind::TurnFailed, error.to_string());
        }
    }

    async fn deliver_head_locked(&self) -> CoreResult<()> {
        self.check_active()?;
        self.defer_goal_locked().await?;
        let _options = self.gate.options.lock().await;
        let prepared = self.prepare_turn_locked(None).await?;
        // Allow deletion and pause throughout Plan preflight. Re-read the
        // actual head before validating its images and taking the claim.
        let _queue = self.queue.lock().await;
        let Some(head) = self.store.list_queue(&self.thread_id)?.into_iter().next() else {
            return self.restore_goal_locked().await;
        };
        if head.pause.is_some() || self.closing.load(Ordering::SeqCst) {
            return Ok(());
        }
        if head.delivery_uncertain {
            return Err(super::independent::unknown_turn());
        }
        self.require_images(
            &prepared.models,
            &head.attachments,
            codes::IMAGES_UNSUPPORTED,
        )
        .await?;
        let input = DraftInput {
            text: head.text,
            attachments: head.attachments,
            references: head.references,
            ..Default::default()
        };
        super::independent::validate_input(&input)?;
        let body = references::compose(&input.text, &input.references)?;
        let (parts, location) = self
            .turn_input(&prepared.cwd, &body, &input.attachments)
            .await?;
        let context = QueueContext {
            cwd: location.cwd.clone(),
            roots: location.available_roots.clone(),
            approval_preset: prepared.options.approval_preset,
        };
        if self
            .store
            .queue_context(head.id)?
            .is_none_or(|old| context.needs_confirmation(&old))
        {
            self.store
                .pause_queue(&self.thread_id, &QueuePause::Configuration { context })?;
            return self.refresh_queue_locked().await;
        }
        let source = Source {
            queue_id: Some(head.id),
            ..Default::default()
        };
        self.submit_turn_locked(prepared, parts, location, &input.references, source)
            .await
            .map_err(delivery_error)?;
        self.state.lock().await.queued_turn = true;
        self.refresh_queue_locked().await
    }
}

impl QueueContext {
    fn needs_confirmation(&self, old: &Self) -> bool {
        use ApprovalPreset::*;
        self.cwd != old.cwd
            || self.roots != old.roots
            || (self.approval_preset != old.approval_preset
                && !matches!(
                    (old.approval_preset, self.approval_preset),
                    (_, ReadOnly) | (FullAccess, WorkspaceWrite | AutoReview)
                ))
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
        let source = Source {
            revision: Some(draft.revision),
            first: Some(id),
            ..Default::default()
        };
        let (parts, location) = self
            .turn_input(&prepared.cwd, &message, &input.attachments)
            .await?;
        self.submit_turn_locked(prepared, parts, location, &input.references, source)
            .await
            .map_err(delivery_error)?;
        Ok(())
    }
}

impl super::RuntimeService {
    pub async fn queue_pause(&self, thread_id: &str) -> CoreResult<()> {
        let runtime = self.ensure_runtime(thread_id).await?;
        runtime.check_active()?;
        runtime.pause_queue(QueuePause::Manual).await
    }

    pub async fn queue_resume(
        &self,
        thread_id: &str,
        confirmed: Option<QueueContext>,
    ) -> CoreResult<()> {
        self.ensure_runtime(thread_id)
            .await?
            .resume_queue(confirmed)
            .await
    }

    pub(crate) async fn resolve_delivery(
        &self,
        client_id: &str,
        action: ReceiptAction,
    ) -> CoreResult<ReceiptOutcome> {
        let store = &self.inner.store;
        let receipt = store.receipt(client_id)?;
        let id = &receipt.thread_id;
        // An acknowledgement may still be in flight. Never compete with it
        // for the same queue entry or draft, including while a view remounts.
        let runtime = self.registered_runtime(id).await;
        if let Some(rt) = &runtime {
            let _op = rt.op.lock().await;
            store.receipt(client_id)?;
        }
        if action != ReceiptAction::Cancel {
            // A saved snapshot from a fresh reader is authoritative. Live
            // messages, text matches and an absent item cannot settle a receipt.
            if self.inner.engine.read_history(id).await.is_ok_and(|history|
                 history.items.iter().any(|item| matches!(&item.kind,
                    TimelineItemKind::UserMessage {client_id: Some(found), ..} if found == client_id)))
            {
                let objective = receipt.revision.and_then(|revision| store.receipt_draft(revision).ok())
                    .filter(|input| input.start_goal).map(|input| input.text);
                {
                    // A concurrent open must see the confirmed input either
                    // in the saved session or in its newly published runtime.
                    let gate = self.open_gate_for(id);
                    let _publication = gate.publication.lock().await;
                    store.finish_delivery(&receipt, DeliveryResolution::Delivered)?;
                    if receipt.queue_id.is_none()
                        && let Ok(session) = store.visible_session(id)
                    {
                        self.inner.event_sink.sessions_changed(session.scope());
                    }
                    if let Some(rt) = self.registered_runtime(id).await {
                        rt.acknowledge_fork_input(&mut *rt.state.lock().await);
                        let _queue = rt.queue.lock().await;
                        rt.refresh_queue_locked().await?;
                    }
                }
                // Delivery is final even when setting the persistent goal fails.
                if let Some(objective) = objective && self.set_goal(id, &objective).await.is_err() {
                    return Ok(ReceiptOutcome::GoalFailed);
                }
                return Ok(ReceiptOutcome::Delivered);
            }
            if action == ReceiptAction::Check {
                return Ok(ReceiptOutcome::Unknown);
            }
        }
        if action == ReceiptAction::Cancel {
            store.finish_delivery(&receipt, DeliveryResolution::Cancelled)?;
            if let Some(rt) = self.registered_runtime(id).await {
                let _queue = rt.queue.lock().await;
                rt.refresh_queue_locked().await?;
            }
            return Ok(ReceiptOutcome::Cancelled);
        }
        let rt = self.ensure_runtime(id).await?;
        let _op = rt.op.lock().await;
        rt.check_active()?;
        let state = rt.state.lock().await;
        if state.busy() {
            return Err(CoreError::new(
                codes::THREAD_BUSY,
                "Wait for the current turn to finish",
            ));
        }
        if let Some(item) = receipt.queue_id {
            if !state
                .queue
                .first()
                .is_some_and(|head| head.id == item && head.delivery_uncertain)
            {
                return Err(CoreError::invalid_request(
                    "Queued message no longer available",
                ));
            }
            drop(state);
            {
                let _queue = rt.queue.lock().await;
                store.finish_delivery(&receipt, DeliveryResolution::Released)?;
                rt.refresh_queue_locked().await?;
            }
            drop(_op);
            rt.resume_queue(None).await?;
        } else {
            drop(state);
            let revision = receipt
                .revision
                .ok_or_else(|| CoreError::invalid_request("Message no longer available"))?;
            let input = store.receipt_draft(revision)?;
            super::independent::validate_input(&input)?;
            let message = references::compose(input.text.trim(), &input.references)?;
            let source = Source {
                revision: Some(revision),
                retry: Some(client_id.into()),
                ..Default::default()
            };
            rt.start_turn_locked(
                &message,
                &input.attachments,
                &input.references,
                None,
                source,
            )
            .await
            .map_err(delivery_error)?;
            drop(_op);
            if input.start_goal && self.set_goal(id, &input.text).await.is_err() {
                return Ok(ReceiptOutcome::GoalFailed);
            }
        }
        Ok(ReceiptOutcome::Retried)
    }
}
