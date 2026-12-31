//! Read-only app-server adapter. 0.179.0 advertises items/list but may
//! reject it with -32601, so ask for full turns on the first pass.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

use super::engine::{HISTORY_TIMEOUT, ProcessCodexEngine};
use super::mapping;
use super::protocol::{HistoryMode, ItemsView, ThreadReadResponse, ThreadStatus, TimedItem, Turn};
use super::transport::Transport;
use crate::core::errors::CoreResult;
use crate::core::history::{HistorySnapshot, TurnBoundary, incomplete};
use crate::core::model::TimelineItem;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    data: Vec<Value>,
    next_cursor: Option<String>,
    items_revision: Option<String>,
}

// The UI representation is lossy (e.g. non-text function outputs are omitted).
// Keep the complete JSON for fork verification only, outside the UI snapshot,
// logs and exports. Object keys are unordered, item order is significant.
#[derive(PartialEq)]
pub(crate) struct ForkTurn {
    id: String,
    status: String,
    items: Vec<Value>,
}

struct Pages<'a> {
    transport: &'a Transport,
    method: &'static str,
    params: Value,
    seen: HashSet<String>,
    done: bool,
}

impl<'a> Pages<'a> {
    fn new(transport: &'a Transport, method: &'static str, params: Value) -> Self {
        Self {
            transport,
            method,
            params,
            seen: HashSet::new(),
            done: false,
        }
    }
    async fn next(&mut self) -> CoreResult<Option<Page>> {
        if self.done {
            return Ok(None);
        }
        let page: Page = self
            .transport
            .request(self.method, self.params.clone(), Some(HISTORY_TIMEOUT))
            .await?;
        if page.data.is_empty() && (page.next_cursor.is_some() || !self.seen.is_empty()) {
            return Err(incomplete("Empty continuation page"));
        }
        if let Some(cursor) = &page.next_cursor {
            if cursor.is_empty() || !self.seen.insert(cursor.clone()) {
                return Err(incomplete("Invalid continuation cursor"));
            }
            self.params["cursor"] = json!(cursor);
        } else {
            self.done = true;
        }
        Ok(Some(page))
    }
}

impl ProcessCodexEngine {
    pub(crate) async fn read_history(&self, id: &str) -> CoreResult<HistorySnapshot> {
        self.read_saved_history(id, None).await
    }

    pub(crate) async fn read_fork_history(
        &self,
        id: &str,
    ) -> CoreResult<(HistorySnapshot, Vec<ForkTurn>)> {
        let mut turns = Vec::new();
        let snapshot = self.read_saved_history(id, Some(&mut turns)).await?;
        Ok((snapshot, turns))
    }

    async fn read_saved_history(
        &self,
        id: &str,
        fork: Option<&mut Vec<ForkTurn>>,
    ) -> CoreResult<HistorySnapshot> {
        let transport = self.spawn_initialized(None).await?;
        let result = read(&transport, id, fork).await;
        transport.close().await;
        result.map_err(|err| {
            if err.code == crate::core::errors::codes::HISTORY_INCOMPLETE {
                err
            } else {
                incomplete(&err.to_string())
            }
        })
    }
}

async fn read(
    transport: &Transport,
    id: &str,
    mut fork: Option<&mut Vec<ForkTurn>>,
) -> CoreResult<HistorySnapshot> {
    let meta: ThreadReadResponse = transport
        .request(
            "thread/read",
            json!({"threadId":id,"includeTurns":false}),
            Some(HISTORY_TIMEOUT),
        )
        .await?;
    if meta.thread.id != id {
        return Err(incomplete("Unexpected thread ID"));
    }
    // Full pages can omit the revision even on paginated threads. Obtain
    // one before requesting items and check it again on the header walk.
    let (mut revision, probe) = if meta.thread.history_mode == HistoryMode::Paginated {
        let first: Page = transport
            .request(
                "thread/turns/list",
                json!({"threadId":id,"itemsView":"notLoaded","sortDirection":"asc","limit":1}),
                Some(HISTORY_TIMEOUT),
            )
            .await?;
        if first.data.len() > 1 || first.next_cursor.as_deref() == Some("") {
            return Err(incomplete("Invalid first turn probe"));
        }
        let header = first
            .data
            .into_iter()
            .next()
            .map(serde_json::from_value::<Turn>)
            .transpose()?
            .as_ref()
            .map(TurnBoundary::from);
        (
            first.items_revision,
            Some((header, first.next_cursor.is_some())),
        )
    } else {
        (None, None)
    };
    let mut turns = Vec::new();
    let mut items = Vec::new();
    let mut last_turn_start = 0;
    let mut pages = Pages::new(
        transport,
        "thread/turns/list",
        json!({"threadId":id,"itemsView":"full","sortDirection":"asc","limit":32,"deferImages":true}),
    );
    while let Some(page) = pages.next().await? {
        check_revision(&mut revision, page.items_revision)?;
        let before = turns.len();
        for mut raw in page.data {
            let data = take_items(&mut raw)?;
            let turn: Turn = serde_json::from_value(raw)?;
            let header = TurnBoundary::from(&turn);
            let mut bodies = Vec::new();
            let mut capture = fork.is_some().then_some(&mut bodies);
            let mut batch = match turn.items_view {
                ItemsView::Full => data
                    .into_iter()
                    .map(|v| map_item(v, &header, None, capture.as_deref_mut()))
                    .collect::<CoreResult<Vec<_>>>()?,
                ItemsView::Summary | ItemsView::NotLoaded => {
                    read_items(transport, id, &header, &data, &mut revision, capture).await?
                }
                ItemsView::Unknown => return Err(incomplete("Unknown history view")),
            };
            if turns.last() == Some(&header) {
                if items[last_turn_start..] != batch
                    || fork
                        .as_ref()
                        .and_then(|saved| saved.last())
                        .is_some_and(|t| t.items != bodies)
                {
                    return Err(incomplete("Changed turn at page boundary"));
                }
                continue;
            }
            if let Some(saved) = fork.as_mut() {
                saved.push(ForkTurn {
                    id: header.id.clone(),
                    status: header.status.clone(),
                    items: bodies,
                });
            }
            turns.push(header);
            last_turn_start = items.len();
            items.append(&mut batch);
        }
        if before == turns.len() && !pages.done {
            return Err(incomplete("No new turns"));
        }
    }
    if let Some((first, more)) = probe
        && (first.as_ref() != turns.first() || more != (turns.len() > 1))
    {
        return Err(incomplete("First turn changed since probe"));
    }
    // The CLI can return null revisions. An independent, cheap reverse walk
    // checks missing pages, order and terminal states without decoding cursors.
    let mut headers = Pages::new(
        transport,
        "thread/turns/list",
        json!({"threadId":id,"itemsView":"notLoaded","sortDirection":"desc","limit":256}),
    );
    let mut expected = turns.iter().rev();
    let mut previous = None;
    while let Some(page) = headers.next().await? {
        if revision.is_some() && page.items_revision.is_none() {
            return Err(incomplete("Lost history revision"));
        }
        check_revision(&mut revision, page.items_revision)?;
        for raw in page.data {
            let header = TurnBoundary::from(&serde_json::from_value::<Turn>(raw)?);
            if previous.as_ref() == Some(&header) {
                continue;
            }
            if expected.next() != Some(&header) {
                return Err(incomplete("Turn list changed or missing a page"));
            }
            previous = Some(header);
        }
    }
    if expected.next().is_some() {
        return Err(incomplete("Incomplete turn list"));
    }
    let running = matches!(meta.thread.status, Some(ThreadStatus::Active { .. }))
        || turns.last().is_some_and(|t| t.status == "inProgress");
    HistorySnapshot::new(id, meta.thread.name, running, turns, items)
}

fn check_revision(saved: &mut Option<String>, current: Option<String>) -> CoreResult<()> {
    if let Some(current) = current
        && *saved.get_or_insert_with(|| current.clone()) != current
    {
        return Err(incomplete("History revision changed"));
    }
    Ok(())
}

fn take_items(raw: &mut Value) -> CoreResult<Vec<Value>> {
    let items = raw
        .get_mut("items")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| incomplete("Missing turn items"))?;
    Ok(std::mem::take(items))
}

fn map_item(
    mut raw: Value,
    turn: &TurnBoundary,
    time: Option<i64>,
    capture: Option<&mut Vec<Value>>,
) -> CoreResult<TimelineItem> {
    if raw["outputDeferred"] == true || raw["id"].as_str().is_none_or(str::is_empty) {
        return Err(incomplete("Incomplete item"));
    }
    let id = raw["id"].as_str().unwrap_or_default().to_owned();
    let timed = if let Some(bodies) = capture {
        if raw["type"].as_str().is_none_or(str::is_empty)
            || (raw["type"] == "functionCallOutput"
                && !matches!(raw["output"], Value::String(_) | Value::Array(_)))
        {
            return Err(incomplete("Unverifiable item body"));
        }
        let timed = TimedItem::deserialize(&raw)?;
        // Item timestamps can also travel in the page envelope.
        if let Some(fields) = raw.as_object_mut() {
            fields.remove("startedAtMs");
        }
        bodies.push(raw);
        timed
    } else {
        serde_json::from_value(raw)?
    };
    if !timed.body.has_body() {
        return Err(incomplete("Missing item body"));
    }
    let mut item = mapping::map_timed_item(
        &turn.id,
        &timed,
        time,
        turn.started_at_ms.unwrap_or_default(),
    );
    // Unknown kinds are never searched/exported. Preserve their actual ID for boundaries.
    item.id = id;
    Ok(item)
}

async fn read_items(
    transport: &Transport,
    id: &str,
    turn: &TurnBoundary,
    summary: &[Value],
    revision: &mut Option<String>,
    mut capture: Option<&mut Vec<Value>>,
) -> CoreResult<Vec<TimelineItem>> {
    let mut pages = Pages::new(
        transport,
        "thread/items/list",
        json!({"threadId":id,"turnId":turn.id,"sortDirection":"asc","limit":128,"deferImages":true}),
    );
    let mut items = Vec::new();
    let mut anchors = summary.iter().peekable();
    while let Some(page) = pages.next().await? {
        check_revision(revision, page.items_revision)?;
        for mut entry in page.data {
            if entry["turnId"] != turn.id || entry["outputDeferred"] == true {
                return Err(incomplete("Wrong turn or output deferred"));
            }
            // Summaries may omit or shorten text. Identity, type and order
            // must still agree with the original protocol items.
            let raw = entry["item"].take();
            if let Some(anchor) = anchors.peek()
                && anchor["id"] == raw["id"]
            {
                if anchor["type"] != raw["type"] {
                    return Err(incomplete("Summary item changed type"));
                }
                anchors.next();
            }
            items.push(map_item(
                raw,
                turn,
                entry["startedAtMs"].as_i64(),
                capture.as_deref_mut(),
            )?);
        }
    }
    // A single terminal page with no anchors is a valid empty turn.
    // Pages::next rejects empty continuations and non-terminal empty pages.
    if anchors.next().is_some() {
        return Err(incomplete("Item page missing a summary anchor"));
    }
    Ok(items)
}
