use super::*;
use crate::core::model::{Draft, FirstDelivery};

impl FirstDelivery {
    pub(crate) fn can_retry(self) -> bool {
        matches!(self, Self::Reserved | Self::Allocated | Self::Created)
    }
}

impl Draft {
    fn first_options(&self, app_default: ApprovalPreset) -> ThreadOptions {
        let session = self
            .recovery
            .as_ref()
            .and_then(|r| r.session_approval_preset);
        let options = self.input.options.clone();
        let inherited = if options.use_app_default {
            app_default
        } else {
            session.unwrap_or(app_default)
        };
        options.resolve(inherited)
    }
}

// The first turn can be executing before the first status event or reply.
// This guard also clears on cancellation, unlike a synthetic lifecycle event.
#[derive(Default)]
pub(super) struct PendingDelivery(AtomicBool);

impl PendingDelivery {
    pub(super) fn is_pending(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    fn begin(&self) -> impl Drop + '_ {
        struct Guard<'a>(&'a AtomicBool);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        self.0.store(true, Ordering::SeqCst);
        Guard(&self.0)
    }
}

fn unknown_start() -> CoreError {
    CoreError::new(
        codes::START_UNCERTAIN,
        "Codex may have created a thread. Check before starting a new draft.",
    )
}

fn unknown_turn() -> CoreError {
    CoreError::new(
        codes::DELIVERY_UNCERTAIN,
        "Check the conversation before resending.",
    )
}

fn validate_input(input: &DraftInput) -> CoreResult<()> {
    for file in &input.attachments {
        let path = std::path::Path::new(&file.path);
        if !path.is_absolute() || !path.is_file() || file.id.trim().is_empty() {
            return Err(CoreError::new(
                codes::ATTACHMENT_INVALID,
                "Invalid or missing attachment",
            ));
        }
        let file = std::fs::File::open(path)
            .map_err(|_| CoreError::new(codes::ATTACHMENT_INVALID, "Attachment cannot be read"))?;
        if file.metadata()?.len() > 25 * 1024 * 1024 {
            return Err(CoreError::new(
                codes::ATTACHMENT_TOO_LARGE,
                "Attachment is too large",
            ));
        }
    }
    Ok(())
}

impl RuntimeService {
    async fn check_first_options(
        &self,
        options: &ThreadOptions,
    ) -> CoreResult<Option<PlanSupport>> {
        if options.model.is_some() || options.thinking.is_some() {
            let models = self.inner.engine.list_models().await?;
            let selected = models.iter().find(|model| {
                options
                    .model
                    .as_ref()
                    .map_or(model.is_default, |id| id == &model.id || id == &model.model)
            });
            if !selected.is_some_and(|model| {
                options.thinking.as_ref().is_none_or(|level| {
                    model
                        .supported_reasoning_efforts
                        .iter()
                        .any(|effort| &effort.reasoning_effort == level)
                })
            }) {
                return Err(CoreError::new(
                    codes::OPTIONS_INVALID,
                    "Unsupported first-message model or reasoning effort",
                ));
            }
        }
        if options.plan_mode {
            Ok(Some(ensure_plan_mode_available(&self.inner.engine).await?))
        } else {
            Ok(None)
        }
    }

    pub(super) async fn start_independent(
        &self,
        input: DraftInput,
        epoch: u64,
    ) -> CoreResult<ThreadSnapshot> {
        let id = input
            .submission_id
            .as_deref()
            .filter(|id| uuid::Uuid::parse_str(id).is_ok())
            .ok_or_else(|| CoreError::invalid_request("Missing draft submission id"))?;
        let _serial = self.inner.independent.lock().await;
        if self.shutdown_started(epoch) {
            return Err(shutting_down_error());
        }
        let store = &self.inner.store;
        let start = store.first_start(id)?;
        if let Some(start) = &start
            && !start.phase.can_retry()
        {
            return match start.phase {
                FirstDelivery::Accepted => {
                    self.open_thread(start.thread_id.as_deref().ok_or_else(unknown_start)?)
                        .await
                }
                FirstDelivery::Uncertain => Err(unknown_turn()),
                _ => Err(unknown_start()),
            };
        }

        let draft = store
            .get_draft(&ConversationTarget::NewIndependent)?
            .filter(|d| d.input == input)
            .ok_or_else(|| {
                CoreError::invalid_request("Save the current independent draft before sending")
            })?;
        validate_input(&input)?;
        let options = draft.first_options(store.get_settings()?.default_approval_preset);
        let mut cancel = self.inner.shutdown_cancel.subscribe();
        let plan = tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut cancel,epoch) => return Err(shutting_down_error()),
            result = self.check_first_options(&options) => result?,
        };
        if self.shutdown_started(epoch) {
            return Err(shutting_down_error());
        }
        let location = store.allocate_directory(id, &input.text)?;
        location.checked_cwd()?;
        let runtime = if let Some(thread_id) = start.and_then(|s| s.thread_id) {
            self.ensure_runtime(&thread_id).await?
        } else {
            let transport = tokio::select! {
                biased;
                _ = wait_for_generation_change(&mut cancel,epoch) => return Err(shutting_down_error()),
                result = self.inner.engine.spawn_initialized(Some(PathBuf::from(&location.cwd))) => result?,
            };
            let params = serde_json::to_value(ThreadStartParams {
                overrides: presets::thread_overrides(&options),
                cwd: Some(location.checked_cwd()?.to_owned()),
                ephemeral: None,
            })?;
            if self.shutdown_started(epoch) {
                return Err(shutting_down_error());
            }
            // Only an explicit rejection is safe to retry. Cancellation or a
            // malformed reply must leave a durable barrier to another start.
            store.transition_start(id, FirstDelivery::Allocated, FirstDelivery::Starting)?;
            let response: ThreadStartResponse = match transport
                .request_with_outcome("thread/start", params, Some(OPEN_TIMEOUT))
                .await
            {
                Ok(value) => serde_json::from_value(value).map_err(|_| unknown_start())?,
                Err(RequestFailure::Rejected(error)) => {
                    store.transition_start(
                        id,
                        FirstDelivery::Starting,
                        FirstDelivery::Allocated,
                    )?;
                    // Release the child process's cwd before offering relocation
                    // or retry. Windows prevents renaming a process's cwd.
                    transport.close().await;
                    return Err(error);
                }
                Err(RequestFailure::Uncertain(_)) => return Err(unknown_start()),
            };
            let thread = response.thread;
            if thread.id.trim().is_empty() {
                return Err(unknown_start());
            }
            let now = mapping::now_ms();
            let session = Session {
                last_opened_at: Some(now),
                ..Session::new(thread.id.clone(), &location, options.clone(), now)
            };
            store.register_first_thread(id, &session)?;
            if self.shutdown_started(epoch) {
                return Err(shutting_down_error());
            }
            let mut state = state_from_thread(
                &thread,
                options.clone(),
                response.model.or(thread.model.clone()),
                response
                    .reasoning_effort
                    .or(thread.reasoning_effort.clone()),
                None,
                Vec::new(),
                false,
            );
            state.codex_approval_preset = mapping::thread_approval_hint(&response.permissions);
            let open = OpenOperation::new(self, &thread.id, Vec::new())?;
            open.run(async |_| open.register(transport, state).await)
                .await?;
            self.live_runtime(&thread.id)
                .await
                .ok_or_else(shutting_down_error)?
        };
        let result = self
            .deliver_first(&runtime, id, &draft, options, plan, epoch)
            .await;
        self.inner
            .event_sink
            .sessions_changed(SessionScope::Independent);
        result
    }

    async fn deliver_first(
        &self,
        runtime: &ThreadRuntime,
        id: &str,
        draft: &Draft,
        options: ThreadOptions,
        plan: Option<PlanSupport>,
        epoch: u64,
    ) -> CoreResult<ThreadSnapshot> {
        let _op = runtime.op.lock().await;
        if self.shutdown_started(epoch) {
            return Err(shutting_down_error());
        }
        {
            let state = runtime.state.lock().await;
            if state.busy() || !state.items.is_empty() {
                return Err(unknown_turn());
            }
        }
        let store = &self.inner.store;
        let _pending = runtime.first_delivery.begin();
        let result = runtime
            .start_first_turn(id, &draft.input, options, plan)
            .await;
        match result {
            Ok(_) => {
                store
                    .accept_first_turn(id, draft.revision)
                    .map_err(|_| unknown_turn())?;
                Ok(runtime.snapshot().await)
            }
            Err(error) => {
                runtime.mark_error(&error).await;
                Err(error)
            }
        }
    }
}

impl RuntimeService {
    pub(crate) async fn relocate(
        &self,
        target: &ConversationTarget,
        path: &str,
        submission_id: Option<&str>,
    ) -> CoreResult<()> {
        let _serial = self.inner.independent.lock().await;
        let store = &self.inner.store;
        let location = store.resolve_target(target)?;
        let Some(id) = location.as_ref().and_then(SessionLocation::directory_id) else {
            return store.relocate_directory(target, path, submission_id);
        };
        let mut ids = store
            .list_sessions(Some(SessionScope::Independent), true)?
            .into_iter()
            .filter(|s| s.directory_id == Some(id))
            .map(|s| s.thread_id)
            .collect::<Vec<_>>();
        ids.sort();
        let gates: Vec<_> = ids.iter().map(|id| self.open_gate_for(id)).collect();
        let mut writers = Vec::new();
        for gate in &gates {
            gate.cancel();
            writers.push(gate.lock.write().await);
        }
        let current = self
            .inner
            .runtimes
            .lock()
            .await
            .values()
            .filter(|rt| rt.location.directory_id() == Some(id))
            .cloned()
            .collect::<Vec<_>>();
        let mut operations = Vec::new();
        for runtime in &current {
            operations.push(runtime.op.lock().await);
            if runtime.state.lock().await.busy() {
                return Err(CoreError::new(
                    codes::THREAD_BUSY,
                    "Finish the running turn before locating this folder",
                ));
            }
        }
        if store.resolve_target(target)? != location {
            return Err(CoreError::invalid_request("Directory changed"));
        }
        store.relocate_directory(target, path, submission_id)?;
        let mut runtimes = self.inner.runtimes.lock().await;
        for rt in &current {
            rt.closing.store(true, Ordering::SeqCst);
            runtimes.remove(&rt.thread_id);
        }
        drop(runtimes);
        drop(operations);
        Self::shutdown_group(current).await;
        self.inner
            .event_sink
            .sessions_changed(SessionScope::Independent);
        Ok(())
    }
}
