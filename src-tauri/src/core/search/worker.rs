use tokio::sync::{Notify, watch};

use super::{FindPage, SearchAction, SearchPage, SearchRequest, SearchText, fold};
use crate::core::RelayCore;
use crate::core::errors::{CoreError, CoreResult};
use crate::core::events::{CoreEvent, NotificationKind, ThreadEvent};
use crate::core::history::HistorySnapshot;
use crate::core::model::TimelineItemKind;
use crate::store::Store;

#[derive(Default)]
pub(crate) struct Indexer {
    pub wake: Notify,
    cancel: watch::Sender<()>,
}

impl Indexer {
    // Capture durable invalidations at publication, before any lossy broadcast.
    // Ignore deltas, queue changes, approvals and ordinary status updates.
    pub fn observe(&self, store: &Store, event: &CoreEvent) {
        let (id, title) = match event {
            CoreEvent::Thread {
                thread_id, event, ..
            } => match event.as_ref() {
                ThreadEvent::Snapshot { snapshot } if !snapshot.read_only => {
                    (thread_id, snapshot.title.as_deref())
                }
                ThreadEvent::TitleChanged { title } => (thread_id, Some(title.as_str())),
                _ => return,
            },
            CoreEvent::Notification { notification }
                if matches!(
                    notification.kind,
                    NotificationKind::TurnCompleted | NotificationKind::TurnFailed
                ) =>
            {
                (&notification.thread_id, None)
            }
            CoreEvent::SessionsChanged { .. } => {
                self.wake.notify_one();
                return;
            }
            _ => return,
        };
        if let Err(error) = store.invalidate_search(id, title) {
            log::warn!("Could not schedule search update: {error}");
        }
        self.wake.notify_one();
    }
}

impl RelayCore {
    /// One cancellable history reader. SQLite is the work queue, so a crash or
    /// pause between pages cannot publish an incomplete cut or lose the job.
    pub async fn run_search_index(&self) {
        let mut cancel = self.indexer.cancel.subscribe();
        loop {
            cancel.borrow_and_update();
            let job = match self.store.next_search_job() {
                Ok(Some(job)) => job,
                result => {
                    if let Err(error) = result {
                        log::warn!("Could not read search queue: {error}");
                    }
                    self.indexer.wake.notified().await;
                    continue;
                }
            };
            let history = tokio::select! {
                biased;
                _ = cancel.changed() => continue,
                history = self.read_history(&job.thread_id) => history,
            };
            let result = match history {
                Ok(history) => {
                    let store = self.store.clone();
                    let task = job.clone();
                    tokio::task::spawn_blocking(move || store.index_history(&task, &history))
                        .await
                        .unwrap_or_else(|_| Err(CoreError::internal("Search indexing interrupted")))
                }
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                log::warn!("Could not index conversation: {}", error.code);
                if let Err(error) = self.store.fail_search_job(&job) {
                    log::warn!("Could not record search failure: {error}");
                    self.indexer.wake.notified().await;
                }
            }
        }
    }

    pub fn change_search_index(&self, action: SearchAction) -> CoreResult<()> {
        self.store.change_index(action)?;
        self.indexer.cancel.send_replace(());
        self.indexer.wake.notify_one();
        Ok(())
    }

    pub fn local_messages(&self, thread_id: &str, offset: u32) -> CoreResult<Vec<String>> {
        self.store.local_messages(thread_id, offset)
    }

    pub fn search_conversations(&self, request: &SearchRequest) -> CoreResult<SearchPage> {
        self.store.search(request)
    }

    pub async fn find_in_thread(&self, id: &str, query: &str, offset: u32) -> CoreResult<FindPage> {
        self.find_matches(id, query, offset, true).await
    }

    pub(crate) async fn find_matches(
        &self,
        id: &str,
        query: &str,
        offset: u32,
        include_tools: bool,
    ) -> CoreResult<FindPage> {
        let session = self.visible_session(id)?;
        if session.missing {
            return Err(CoreError::not_found("Thread", id));
        }
        let needle = fold(query.trim());
        if needle.is_empty() {
            return Ok(FindPage::default());
        }
        let offset = offset as usize;
        // Find remains usable during a rebuild. Live reads also cover new text
        // since the last completed turn, without indexing token deltas.
        let page = if !include_tools
            && !self.runtime.search_is_running(id).await
            && let Ok(Some(page)) = self.store.indexed_hits(id, &needle, offset)
        {
            page
        } else {
            let history = self.read_history(id).await?;
            tokio::task::spawn_blocking(move || find_page(&history, &needle, offset, include_tools))
                .await
                .map_err(|_| CoreError::internal("Find interrupted"))?
        };
        let current = self.visible_session(id)?;
        if current.missing || current.archived_at != session.archived_at {
            return Err(CoreError::not_found("Thread", id));
        }
        Ok(page)
    }
}

// Local Find walks outputs in item order. They never enter fragments(),
// SQLite, the global Matches expansion, or the cross-thread quote picker.
fn find_page(
    history: &HistorySnapshot,
    needle: &str,
    offset: usize,
    include_tools: bool,
) -> FindPage {
    let mut page = FindPage::default();
    let mut fragments = history.fragments().into_iter().peekable();
    for (index, item) in history.items.iter().enumerate() {
        let Some(turn_id) = item.turn_id.as_deref() else {
            continue;
        };
        let mut collect = |display: &str, attachment_index| {
            SearchText {
                turn_id,
                item_id: &item.id,
                attachment_index,
                display,
                folded: &fold(display),
            }
            .collect_hits(needle, offset, &mut page, false);
        };
        while let Some(part) = fragments.next_if(|part| part.item_index == index) {
            collect(&part.display, part.attachment_index);
        }
        if include_tools {
            match &item.kind {
                TimelineItemKind::CommandExecution {
                    output: Some(text), ..
                }
                | TimelineItemKind::DynamicToolCall {
                    output_json: Some(text),
                    ..
                } => collect(text, None),
                TimelineItemKind::McpToolCall {
                    result_json, error, ..
                } => {
                    let text = [result_json.as_deref(), error.as_deref()]
                        .into_iter()
                        .flatten()
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                    collect(&text, None);
                }
                _ => {}
            }
        }
    }
    page
}
