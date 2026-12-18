//! Read-only app-server requests never resume a thread or contact its provider.
use super::{Activity, Codex, Failure, SessionCommand, turn_outcome};
use crate::Outcome;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub thread_id: String,
    pub cwd: PathBuf,
    pub provider_id: Uuid,
    pub model: String,
    pub preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadPage {
    pub threads: Vec<ThreadSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub turns: Vec<HistoryTurn>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryTurn {
    pub turn_id: String,
    pub text: String,
    pub items: Vec<Message>,
    pub outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    data: Vec<Value>,
    next_cursor: Option<String>,
}

impl Codex {
    async fn page(&self, method: &'static str, params: Value) -> Result<Page, Failure> {
        let (reply, result) = oneshot::channel();
        self.enqueue(SessionCommand::Read {
            method,
            params,
            reply,
        })
        .await?;
        let value = result.await.map_err(|_| Failure::Offline)??;
        serde_json::from_value(value).map_err(|_| Failure::RequestFailed)
    }

    pub async fn threads(&self, cursor: Option<String>) -> Result<ThreadPage, Failure> {
        // An empty filter includes non-default providers, including retired IDs.
        let page = self
            .page(
                "thread/list",
                json!({
                    "cursor": cursor, "limit": 50, "modelProviders": []
                }),
            )
            .await?;
        let threads = page
            .data
            .iter()
            .filter_map(|thread| {
                let id = thread["modelProvider"].as_str()?.strip_prefix("relay_")?;
                if thread["parentThreadId"].is_string() {
                    return None;
                }
                Some(ThreadSummary {
                    thread_id: thread["id"].as_str()?.to_owned(),
                    cwd: thread["cwd"].as_str()?.into(),
                    provider_id: id.parse().ok()?,
                    model: thread["model"].as_str()?.to_owned(),
                    activity: Activity::from_status(&thread["status"]),
                    preview: thread["preview"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(100)
                        .collect(),
                })
            })
            .collect();
        Ok(ThreadPage {
            threads,
            next_cursor: page.next_cursor,
        })
    }

    /// Idle and unloaded threads have no turn results in thread/list. Fetch
    /// only the last result for a sidebar row missing from the local index.
    pub async fn latest_outcome(&self, thread: &str) -> Result<Option<Outcome>, Failure> {
        let page = self.page("thread/turns/list", json!({
            "threadId": thread, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded"
        })).await?;
        Ok(page
            .data
            .first()
            .and_then(|turn| turn["status"].as_str())
            .and_then(turn_outcome))
    }

    /// Each page is chronological. The cursor points to the next older page.
    pub async fn history(
        &self,
        thread: &str,
        cursor: Option<String>,
        limit: u8,
    ) -> Result<HistoryPage, Failure> {
        let page = self
            .page(
                "thread/turns/list",
                json!({
                    "threadId": thread, "cursor": cursor, "limit": limit.clamp(1, 50),
                    "sortDirection": "desc", "itemsView": "full"
                }),
            )
            .await?;
        let turns = page
            .data
            .into_iter()
            .rev()
            .map(history_turn)
            .collect::<Result<_, _>>()?;
        Ok(HistoryPage {
            turns,
            next_cursor: page.next_cursor,
        })
    }
}

fn history_turn(turn: Value) -> Result<HistoryTurn, Failure> {
    let required = |key: &str| {
        turn[key]
            .as_str()
            .map(str::to_owned)
            .ok_or(Failure::RequestFailed)
    };
    let mut text = Vec::new();
    let mut items = Vec::new();
    for item in turn["items"].as_array().ok_or(Failure::RequestFailed)? {
        match item["type"].as_str() {
            Some("userMessage") => {
                for part in item["content"].as_array().ok_or(Failure::RequestFailed)? {
                    if part["type"] == "text"
                        && let Some(value) = part["text"].as_str()
                    {
                        text.push(value);
                    }
                }
            }
            Some("agentMessage") => {
                let message: Message =
                    serde_json::from_value(item.clone()).map_err(|_| Failure::RequestFailed)?;
                items.push(message);
            }
            _ => (),
        }
    }
    let status = turn["status"].as_str().ok_or(Failure::RequestFailed)?;
    Ok(HistoryTurn {
        turn_id: required("id")?,
        outcome: turn_outcome(status),
        activity: (status == "inProgress").then_some(Activity::Generating),
        text: text.join("\n"),
        items,
    })
}
