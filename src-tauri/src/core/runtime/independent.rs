use super::*;
use crate::core::model::{Draft, DraftOptions, FirstDelivery};

impl FirstDelivery {
    pub(crate) fn can_retry(self) -> bool {
        matches!(self, Self::Reserved | Self::Allocated | Self::Created)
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
    // Codex counts Unicode characters, including file references appended
    // to the outgoing text. Local images are separate input items.
    const MAX_CHARS: usize = 1_048_576;
    for item in presets::build_user_input(input.text.trim(), &input.attachments) {
        if let protocol::UserInput::Text { text, .. } = item
            && text.chars().nth(MAX_CHARS).is_some()
        {
            return Err(CoreError::new(
                codes::INPUT_TOO_LARGE,
                "Message exceeds the Codex input limit",
            ));
        }
    }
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
    async fn check_first_options(&self, options: &DraftOptions) -> CoreResult<Option<PlanSupport>> {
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

    async fn recover_first_runtime(
        &self,
        id: &str,
        thread_id: &str,
        draft: &mut Draft,
    ) -> CoreResult<Option<Arc<ThreadRuntime>>> {
        let open = OpenOperation::new(self, thread_id, Vec::new())?;
        open.run(async |session| {
            if let Some(runtime) = self.live_runtime(thread_id).await {
                return Ok(Some(runtime));
            }
            // A catalog read can say "thread not loaded" for an empty thread.
            // Ask resume directly. A read failure after resume is still fatal.
            if self.open_thread_inner(&session, &open).await?.is_some() {
                return self
                    .live_runtime(thread_id)
                    .await
                    .map(Some)
                    .ok_or_else(shutting_down_error);
            }
            let _options = open.gate.options.lock().await;
            let _publication = open.gate.publication.lock().await;
            let latest = self.inner.store.visible_session(thread_id)?;
            self.inner
                .store
                .release_unpersisted_thread(id, &latest, draft)?;
            if let Some(stale) = self.inner.runtimes.lock().await.remove(thread_id) {
                stale.closing.store(true, Ordering::SeqCst);
            }
            self.inner
                .event_sink
                .sessions_changed(SessionScope::Independent);
            Ok(None)
        })
        .await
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

        let mut draft = store
            .get_draft(&ConversationTarget::NewIndependent)?
            .filter(|d| d.input == input)
            .ok_or_else(|| {
                CoreError::invalid_request("Save the current independent draft before sending")
            })?;
        validate_input(&input)?;
        let app_default = store.get_settings()?.default_approval_preset;
        let mut cancel = self.inner.shutdown_cancel.subscribe();
        let plan = tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut cancel,epoch) => return Err(shutting_down_error()),
            result = self.check_first_options(&draft.input.options) => result?,
        };
        if self.shutdown_started(epoch) {
            return Err(shutting_down_error());
        }
        let location = store.allocate_directory(id, &input.text)?;
        location.checked_cwd()?;
        let recovered = match start.and_then(|s| s.thread_id) {
            Some(thread_id) => {
                self.recover_first_runtime(id, &thread_id, &mut draft)
                    .await?
            }
            None => None,
        };
        let runtime = if let Some(runtime) = recovered {
            runtime
        } else {
            let transport = tokio::select! {
                biased;
                _ = wait_for_generation_change(&mut cancel,epoch) => return Err(shutting_down_error()),
                result = self.inner.engine.spawn_initialized(Some(PathBuf::from(location.checked_cwd()?))) => result?,
            };
            let options = draft.input.options.resolve(app_default, None);
            let params = thread_start_params(&location, &options)?;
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
            let (session, mut state) = new_session_state(response, &location, options);
            store.register_first_thread(id, &session, &draft)?;
            // Registration has applied the selection. From here, honor any
            // session edits that complete before the first turn acquires its lock.
            draft.input.options.approval_preset = None;
            if self.shutdown_started(epoch) {
                return Err(shutting_down_error());
            }
            let thread_id = &session.thread_id;
            let open = OpenOperation::new(self, thread_id, Vec::new())?;
            open.run(async |_| {
                let _publication = open.gate.publication.lock().await;
                state.options = store.visible_session(thread_id)?.options;
                open.register(transport, state).await
            })
            .await?;
            self.live_runtime(thread_id)
                .await
                .ok_or_else(shutting_down_error)?
        };
        let result = self
            .deliver_first(&runtime, id, &draft, app_default, plan, epoch)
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
        app_default: ApprovalPreset,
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
        let result = runtime.start_first_turn(id, draft, app_default, plan).await;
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
