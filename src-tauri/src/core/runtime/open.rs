use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::{
    OpenGate, ProjectLifetime, RuntimeService, RuntimeState, ThreadRuntime, open_cancelled_error,
    wait_for_generation_change,
};
use crate::codex::transport::Transport;
use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::events::{CoreEvent, ThreadEvent};
use crate::core::model::{Session, ThreadSnapshot};

// Capture the registration before waiting. Removing and re-adding a directory
// reuses its project id but must cancel every open from the old registration.
pub(super) struct OpenOperation<'a> {
    service: &'a RuntimeService,
    pub(super) thread_id: &'a str,
    pub(super) ancestors: Vec<String>,
    pub(super) gate: Arc<OpenGate>,
    pub(super) lifetime: ProjectLifetime,
    generation: u64,
    shutdown_epoch: u64,
}

impl<'a> OpenOperation<'a> {
    pub(super) fn new(
        service: &'a RuntimeService,
        thread_id: &'a str,
        ancestors: Vec<String>,
    ) -> CoreResult<Self> {
        let shutdown_epoch = service.inner.shutdown_epoch.load(Ordering::SeqCst);
        if service.shutdown_started(shutdown_epoch) {
            return Err(open_cancelled_error(thread_id, "Relay is shutting down"));
        }
        let gate = service.open_gate_for(thread_id);
        let generation = gate.generation.load(Ordering::SeqCst);
        let root = ancestors.first().map(String::as_str).unwrap_or(thread_id);
        let session = service
            .inner
            .store
            .get_session(root)?
            .ok_or_else(|| CoreError::not_found("Thread", root))?;
        let lifetime = service.project_lifetime(session.project_id)?;
        Ok(Self {
            service,
            thread_id,
            ancestors,
            gate,
            lifetime,
            generation,
            shutdown_epoch,
        })
    }

    // Re-read under the open guards, including before reusing a live child.
    fn root_session(&self) -> CoreResult<Session> {
        let root = self
            .ancestors
            .first()
            .map(String::as_str)
            .unwrap_or(self.thread_id);
        let session = self
            .service
            .inner
            .store
            .get_session(root)?
            .filter(|session| session.project_id == self.lifetime.project.id)
            .ok_or_else(|| CoreError::not_found("Thread", root))?;
        if session.is_archived() {
            return Err(CoreError::new(
                codes::THREAD_NOT_READY,
                "Unarchive this thread before opening it",
            ));
        }
        Ok(session)
    }

    fn check(&self) -> CoreResult<()> {
        self.lifetime.check()?;
        if self.service.shutdown_started(self.shutdown_epoch)
            || !self.gate.is_current(self.generation)
        {
            return Err(open_cancelled_error(
                self.thread_id,
                "Thread open was cancelled",
            ));
        }
        Ok(())
    }

    pub(super) async fn run(
        &self,
        work: impl AsyncFnOnce(Session) -> CoreResult<ThreadSnapshot>,
    ) -> CoreResult<ThreadSnapshot> {
        let mut gate_cancel = self.gate.cancel.subscribe();
        let mut shutdown_cancel = self.service.inner.shutdown_cancel.subscribe();
        let ancestors: Vec<_> = self
            .ancestors
            .iter()
            .map(|id| self.service.open_gate_for(id))
            .collect();
        let mut root_cancel = ancestors.first().unwrap_or(&self.gate).cancel.subscribe();
        let open = async {
            // Always lock root to leaf. Sibling opens may run concurrently,
            // while deletion holds an exclusive guard through catalog commit.
            let mut parents = Vec::new();
            for ancestor in &ancestors {
                parents.push(ancestor.lock.read().await);
            }
            let _open_guard = self.gate.lock.write().await;
            self.check()?;
            work(self.root_session()?).await
        };
        tokio::select! {
            biased;
            _ = wait_for_generation_change(&mut gate_cancel, self.generation) => {
                Err(open_cancelled_error(self.thread_id, "Thread open was cancelled"))
            }
            _ = root_cancel.changed(), if !ancestors.is_empty() => {
                Err(open_cancelled_error(self.thread_id, "Parent thread was closed"))
            }
            _ = wait_for_generation_change(&mut shutdown_cancel, self.shutdown_epoch) => {
                Err(open_cancelled_error(self.thread_id, "Relay is shutting down"))
            }
            result = self.lifetime.run(open) => result,
        }
    }

    pub(super) async fn register(
        &self,
        transport: Transport,
        state: RuntimeState,
    ) -> CoreResult<ThreadSnapshot> {
        let inner = &self.service.inner;
        let runtime = Arc::new(ThreadRuntime::new(
            inner,
            self.thread_id.to_owned(),
            &self.lifetime.project,
            self.ancestors.clone(),
            transport,
            state,
            Arc::clone(&self.gate),
        ));
        let snapshot = runtime.snapshot().await;
        {
            let mut runtimes = inner.runtimes.lock().await;
            self.check()?;
            runtimes.insert(self.thread_id.to_owned(), Arc::clone(&runtime));
        }
        // Publish the initial sequence before the live loop emits any deltas.
        inner.event_sink.emit(CoreEvent::Thread {
            thread_id: self.thread_id.to_owned(),
            seq: snapshot.seq,
            event: Box::new(ThreadEvent::Snapshot { snapshot }),
        });
        runtime.spawn_event_loop();
        if runtime.read_only {
            Ok(runtime.snapshot().await)
        } else {
            Ok(self.service.opened_snapshot(self.thread_id, &runtime).await)
        }
    }
}
