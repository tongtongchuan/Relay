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

impl HistoryPage {
    /// Materialize only inline images. An invalid image must not prevent
    /// reading the rest of the conversation or expose an external path.
    pub fn cache_images(&mut self, profile: &crate::profile::Profile) {
        for image in self.turns.iter_mut().flat_map(|turn| &mut turn.images) {
            *image = profile
                .store_image(image)
                .unwrap_or(Uuid::nil())
                .to_string();
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryTurn {
    #[serde(flatten)]
    pub summary: TurnSummary,
    pub text: String,
    pub items: Vec<Message>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnSummary {
    pub turn_id: String,
    pub outcome: Option<Outcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
}

impl TurnSummary {
    fn parse(turn: &Value) -> Result<Self, Failure> {
        let status = turn["status"].as_str().ok_or(Failure::RequestFailed)?;
        Ok(Self {
            turn_id: turn["id"]
                .as_str()
                .ok_or(Failure::RequestFailed)?
                .to_owned(),
            outcome: turn_outcome(status),
            activity: (status == "inProgress").then_some(Activity::Generating),
        })
    }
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
    async fn read(&self, method: &'static str, params: Value) -> Result<Value, Failure> {
        let (reply, result) = oneshot::channel();
        self.enqueue(SessionCommand::Read {
            method,
            params,
            reply,
        })
        .await?;
        result.await.map_err(|_| Failure::Offline)?
    }

    async fn page(&self, method: &'static str, params: Value) -> Result<Page, Failure> {
        serde_json::from_value(self.read(method, params).await?).map_err(|_| Failure::RequestFailed)
    }

    pub async fn image_support(&self) -> Result<std::collections::BTreeMap<String, bool>, Failure> {
        let mut models = std::collections::BTreeMap::new();
        let mut cursor = None;
        loop {
            let page = self
                .page("model/list", json!({"includeHidden":true,"cursor":cursor}))
                .await?;
            for model in page.data {
                if let (Some(id), Some(modes)) =
                    (model["id"].as_str(), model["inputModalities"].as_array())
                {
                    models.insert(id.to_owned(), modes.iter().any(|v| v == "image"));
                }
            }
            if page.next_cursor.is_none() || cursor == page.next_cursor {
                break;
            }
            cursor = page.next_cursor;
        }
        Ok(models)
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

    // Only thread status distinguishes a running turn from an approval wait.
    async fn check_activity(&self, thread: &str, turn: &mut TurnSummary) -> Result<(), Failure> {
        if turn.activity.is_some() {
            let result = self
                .read(
                    "thread/read",
                    json!({"threadId":thread, "includeTurns":false}),
                )
                .await?;
            if result["thread"]["id"] != thread {
                return Err(Failure::WrongTarget);
            }
            // A turn can finish between reads. Leave it pending until the
            // next turns page confirms the result.
            if let Some(activity) = Activity::from_status(&result["thread"]["status"]) {
                turn.activity = Some(activity);
            }
        }
        Ok(())
    }

    /// Sidebar reads never load message bodies, even while a turn is running.
    pub async fn latest_turn(&self, thread: &str) -> Result<Option<TurnSummary>, Failure> {
        let page = self.page("thread/turns/list", json!({
            "threadId": thread, "limit": 1, "sortDirection": "desc", "itemsView": "notLoaded"
        })).await?;
        let Some(latest) = page.data.first() else {
            return Ok(None);
        };
        let mut summary = TurnSummary::parse(latest)?;
        self.check_activity(thread, &mut summary).await?;
        Ok(Some(summary))
    }

    /// Each page is chronological. The cursor points to the next older page.
    pub async fn history(
        &self,
        thread: &str,
        cursor: Option<String>,
        limit: u8,
    ) -> Result<HistoryPage, Failure> {
        // A single turn can contain up to 8 MiB of image data before base64.
        // Keep each frame below the stdio limit and bound the size of a page.
        let mut turns = vec![];
        let mut next_cursor = cursor.clone();
        let mut bytes = 0;
        for _ in 0..limit.clamp(1, 50) {
            let page = self
                .page(
                    "thread/turns/list",
                    json!({
                        "threadId":thread,"cursor":next_cursor,"limit":1,
                        "sortDirection":"desc","itemsView":"full"
                    }),
                )
                .await?;
            if next_cursor.is_some() && page.next_cursor == next_cursor {
                return Err(Failure::RequestFailed);
            }
            next_cursor = page.next_cursor;
            for item in page.data {
                let turn = history_turn(item)?;
                bytes += turn.images.iter().map(String::len).sum::<usize>();
                turns.push(turn);
            }
            if bytes >= 4 * 1024 * 1024 || next_cursor.is_none() {
                break;
            }
        }
        turns.reverse();
        if cursor.is_none()
            && let Some(last) = turns.last_mut()
        {
            self.check_activity(thread, &mut last.summary).await?;
        }
        Ok(HistoryPage { turns, next_cursor })
    }
}

fn history_turn(turn: Value) -> Result<HistoryTurn, Failure> {
    let mut text = Vec::new();
    let mut items = Vec::new();
    let mut images = Vec::new();
    for item in turn["items"].as_array().ok_or(Failure::RequestFailed)? {
        match item["type"].as_str() {
            Some("userMessage") => {
                for part in item["content"].as_array().ok_or(Failure::RequestFailed)? {
                    if part["type"] == "text"
                        && let Some(value) = part["text"].as_str()
                    {
                        text.push(value);
                    } else if part["type"] == "image" || part["type"] == "localImage" {
                        images.push(part["url"].as_str().unwrap_or_default().to_owned());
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
    Ok(HistoryTurn {
        summary: TurnSummary::parse(&turn)?,
        text: text.join("\n"),
        images,
        items,
    })
}
