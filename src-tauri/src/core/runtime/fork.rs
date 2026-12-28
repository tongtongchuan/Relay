use std::sync::atomic::Ordering;

use super::{RuntimeService, ThreadRuntime, ensure_response_roots, location, validate_location};
use crate::codex::protocol::{ThreadForkBoundary, ThreadForkParams, ThreadStatus};
use crate::codex::{CodexCatalog, ForkTurn, mapping, presets};
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::history::HistorySnapshot;
use crate::core::model::{
    ConversationTarget, DraftInput, ForkBoundary, ForkPoint, Session, ThreadSnapshot,
    TimelineItemKind,
};

fn busy() -> CoreError {
    CoreError::new(
        codes::FORK_BUSY,
        "Wait for the source conversation to be idle",
    )
}

fn invalid_position() -> CoreError {
    CoreError::new(
        codes::FORK_POSITION,
        "The selected message is no longer a stable fork boundary",
    )
}

struct ForkPlan {
    prefix: Vec<ForkTurn>,
    boundary: Option<ThreadForkBoundary>,
    draft: Option<DraftInput>,
}

impl ForkPlan {
    fn resolve(
        history: HistorySnapshot,
        mut prefix: Vec<ForkTurn>,
        point: Option<&ForkPoint>,
    ) -> CoreResult<Self> {
        if history.running || history.turns.iter().any(|t| t.status == "inProgress") {
            return Err(busy());
        }
        if history.turns.iter().any(|t| {
            t.id.trim().is_empty()
                || !matches!(t.status.as_str(), "completed" | "failed" | "interrupted")
        }) {
            return Err(invalid_position());
        }
        let Some(point) = point else {
            return Ok(Self {
                prefix,
                boundary: None,
                draft: None,
            });
        };

        let pos = &point.position;
        if pos.item_id.trim().is_empty() {
            return Err(invalid_position());
        }
        let turn_index = history
            .turns
            .iter()
            .position(|t| t.id == pos.turn_id)
            .ok_or_else(invalid_position)?;
        let mut turn = history
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.turn_id.as_ref() == Some(&pos.turn_id));
        let (first, _) = turn.next().ok_or_else(invalid_position)?;
        let last = turn.next_back().map_or(first, |(index, _)| index);
        let mut matches = history.items[first..=last]
            .iter()
            .enumerate()
            .filter(|(_, item)| item.id == pos.item_id);
        let (offset, item) = matches.next().ok_or_else(invalid_position)?;
        if matches.next().is_some() {
            return Err(invalid_position());
        }

        let (include_turn, draft) = match (&item.kind, point.boundary) {
            (
                TimelineItemKind::UserMessage {
                    text, attachments, ..
                },
                ForkBoundary::BeforeInput,
            ) if offset == 0 && (!text.is_empty() || !attachments.is_empty()) => (
                false,
                Some(DraftInput {
                    text: text.clone(),
                    attachments: attachments.clone(),
                    ..Default::default()
                }),
            ),
            (TimelineItemKind::AssistantMessage { text }, ForkBoundary::ThroughReply)
                if first + offset == last && !text.is_empty() =>
            {
                (true, None)
            }
            (
                TimelineItemKind::UserMessage { .. } | TimelineItemKind::AssistantMessage { .. },
                ForkBoundary::BeforeTurn,
            ) => (false, None),
            (
                TimelineItemKind::UserMessage { .. } | TimelineItemKind::AssistantMessage { .. },
                ForkBoundary::ThroughTurn,
            ) => (true, None),
            _ => return Err(invalid_position()),
        };
        let boundary = if include_turn {
            prefix.truncate(turn_index + 1);
            ThreadForkBoundary::LastTurnId(pos.turn_id.clone())
        } else {
            prefix.truncate(turn_index);
            ThreadForkBoundary::BeforeTurnId(pos.turn_id.clone())
        };
        Ok(Self {
            prefix,
            boundary: Some(boundary),
            draft,
        })
    }
}

async fn check_idle(runtime: Option<&ThreadRuntime>) -> CoreResult<()> {
    if let Some(rt) = runtime {
        let state = rt.state.lock().await;
        if state.busy() || !state.pending.is_empty() || rt.closing.load(Ordering::SeqCst) {
            return Err(busy());
        }
    }
    Ok(())
}

impl RuntimeService {
    pub async fn fork(&self, thread_id: &str) -> CoreResult<ThreadSnapshot> {
        self.fork_at(thread_id, None).await
    }

    pub(crate) async fn fork_at(
        &self,
        thread_id: &str,
        point: Option<ForkPoint>,
    ) -> CoreResult<ThreadSnapshot> {
        // Follow relocation's lock order. Deletion cannot pass its sharing
        // check between validating the source and registering the new owner.
        let store = &self.inner.store;
        let independent = if store.visible_session(thread_id)?.directory_id.is_some() {
            Some(self.inner.independent.try_lock().map_err(|_| busy())?)
        } else {
            None
        };
        let gate = self.open_gate_for(thread_id);
        let source = gate.lock.try_write().map_err(|_| busy())?;
        if gate.first_delivery.is_pending() {
            return Err(busy());
        }
        let runtime = self.registered_runtime(thread_id).await;
        check_idle(runtime.as_deref()).await?;
        let target = ConversationTarget::session(thread_id);
        let lifetime = self.target_lifetime(&target)?;
        let session = store.visible_session(thread_id)?;
        if session.missing || session.is_archived() {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Open an active conversation to fork it",
            ));
        }
        validate_location(&lifetime.location)?;

        // Codex forks the persisted rollout. A live delta or a temporary Plan
        // must never stand in for an item or a completed turn in that rollout.
        let (history, turns) = lifetime
            .run(self.inner.engine.read_fork_history(thread_id))
            .await?;
        // Let pending notifications settle while reading. Recheck under the
        // delivery lock and hold it through publication so no send can race
        // the fork, even if turn/start has not acknowledged a turn ID yet.
        let operation = runtime
            .as_ref()
            .map(|rt| rt.op.try_lock())
            .transpose()
            .map_err(|_| busy())?;
        check_idle(runtime.as_deref()).await?;
        super::history::check_saved_inputs(&history, &gate.acknowledged_inputs.lock())?;
        let plan = ForkPlan::resolve(history, turns, point.as_ref())?;
        let current = store.visible_session(thread_id)?;
        if current.is_archived() || current.missing || current.last_sent_at != session.last_sent_at
        {
            return Err(busy());
        }
        let initial = location::opening_location(store, &target, &lifetime.location)?;
        let process = lifetime
            .run(self.inner.engine.prepare_fork(&initial.cwd))
            .await?;
        // Initialization can outlast a settings edit. Resolve the primary and
        // roots together before protecting or dispatching a possible child.
        let location = location::opening_location(store, &target, &initial)?;
        let params = ThreadForkParams {
            thread_id: thread_id.to_owned(),
            boundary: plan.boundary,
            defer_goal_continuation: true,
            cwd: Some(location.cwd.clone()),
            runtime_workspace_roots: Some(location.available_roots.clone()),
            sandbox: presets::thread_overrides(&current.options)
                .approval
                .map(|approval| approval.sandbox),
            exclude_turns: Some(true),
        };
        let protection = store.protect_fork(&current)?;
        let response = match lifetime.run(process.send(params)).await {
            Ok(response) => response,
            Err(error) if error.code == codes::PROJECT_NOT_FOUND => {
                return Err(CoreError::fork_uncertain().with_detail(error.to_string()));
            }
            Err(error) if error.code == codes::FORK_UNCERTAIN => return Err(error),
            Err(error) => {
                store.fork_rejected(protection)?;
                return Err(error);
            }
        };

        let id = response.thread.id;
        let unverified = || {
            CoreError::new(
                codes::FORK_UNVERIFIED,
                "Could not verify the fork. Check Codex before retrying.",
            )
            .with_detail(&id)
        };
        if id.trim().is_empty()
            || id == thread_id
            || location::ensure_response_cwd(&location, response.cwd.as_deref()).is_err()
            || response.thread.forked_from_id.as_deref() != Some(thread_id)
            || matches!(response.thread.status, Some(ThreadStatus::Active { .. }))
            || store.get_session(&id).map_err(|_| unverified())?.is_some()
        {
            return Err(unverified());
        }
        if let Err(error) =
            ensure_response_roots(&location.available_roots, &response.runtime_workspace_roots)
        {
            // Preserve the project capability error and clean up only a
            // newly identified child, never the source or a registered ID.
            self.inner
                .engine
                .delete_thread(&id)
                .await
                .map_err(|_| unverified())?;
            store.fork_rejected(protection)?;
            return Err(error);
        }
        let (fork, turns) = lifetime
            .run(self.inner.engine.read_fork_history(&id))
            .await
            .map_err(|_| unverified())?;
        if fork.running || turns != plan.prefix {
            return Err(unverified());
        }

        let created = |error: CoreError| {
            log::warn!("Fork {id} could not be registered or opened: {error}");
            CoreError::new(
                codes::FORK_CREATED,
                "Codex created a fork. Check it before retrying.",
            )
            .with_detail(&id)
        };
        let forked_session = Session {
            forked_from: Some(thread_id.to_owned()),
            fork_position: point.map(|p| p.position),
            ..Session::new(id.clone(), &location, current.options, mapping::now_ms())
        };
        {
            let _guard = self.inner.runtimes.lock().await;
            lifetime.check().map_err(&created)?;
            store
                .insert_fork(&forked_session, plan.draft.as_ref(), protection)
                .map_err(&created)?;
        }
        drop(operation);
        drop(source);
        drop(independent);
        let result = lifetime.run(self.open_thread(&id)).await;
        self.inner.event_sink.sessions_changed(session.scope());
        result.map_err(created)
    }
}
