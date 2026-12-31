//! Read-only composer queries. Only the fields rendered by Relay cross IPC.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;
use std::time::Duration;

use super::{protocol::UserInput, transport::Transport};
use crate::core::errors::{CoreError, CoreResult};

const TIMEOUT: Option<Duration> = Some(Duration::from_secs(30));

#[derive(Clone, Copy, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Inspection {
    Skills,
    Mcp,
    Status,
}

#[derive(Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InspectionResult {
    Skills {
        skills: Vec<SkillInfo>,
    },
    Mcp {
        servers: Vec<ServerInfo>,
    },
    Status {
        context: Option<ContextUsage>,
        windows: Vec<QuotaWindow>,
        error: Option<String>,
    },
}

#[derive(Clone, Copy, Serialize, Type)]
pub struct ContextUsage {
    pub used: i64,
    pub capacity: Option<i64>,
}

impl ContextUsage {
    pub fn from_notification(params: &Value) -> Option<Self> {
        let usage = params.get("tokenUsage")?;
        Some(Self {
            used: usage.pointer("/last/totalTokens")?.as_i64()?,
            capacity: usage["modelContextWindow"].as_i64(),
        })
    }
}

#[derive(Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    used_percent: i64,
    window_duration_mins: Option<i64>,
    resets_at: Option<i64>,
}

#[derive(Deserialize, Serialize, Type)]
pub struct SkillInfo {
    name: String,
    description: String,
    #[serde(skip_serializing)]
    path: String,
    #[serde(skip_serializing)]
    enabled: bool,
}

#[derive(Serialize, Type)]
pub struct ServerInfo {
    name: String,
    auth: Option<String>,
    status: Option<String>,
    tools: Vec<String>,
    error: Option<String>,
}

async fn skills(transport: &Transport, cwd: Option<&str>) -> CoreResult<Vec<SkillInfo>> {
    #[derive(Deserialize)]
    struct Entry {
        skills: Vec<SkillInfo>,
    }
    #[derive(Deserialize)]
    struct Reply {
        data: Vec<Entry>,
    }
    let reply: Reply = transport
        .request(
            "skills/list",
            json!({"cwds": cwd.into_iter().collect::<Vec<_>>() }),
            TIMEOUT,
        )
        .await?;
    Ok(reply
        .data
        .into_iter()
        .flat_map(|e| e.skills)
        .filter(|s| s.enabled)
        .collect())
}

// Resolve names in the active workspace. Never take a skill path from message text.
pub(crate) async fn append_skills(
    input: &mut Vec<UserInput>,
    transport: &Transport,
    cwd: &str,
    text: &str,
) {
    if !text.contains('$') {
        return;
    }
    let names: std::collections::HashSet<_> = crate::core::references::user_parts(text)
        .into_iter()
        .filter_map(|part| match part {
            crate::core::references::MessagePart::Markdown(range) => Some(&text[range]),
            _ => None,
        })
        .flat_map(str::split_whitespace)
        .filter_map(|word| word.strip_prefix('$'))
        .filter(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        })
        .collect();
    if names.is_empty() {
        return;
    }
    // An ordinary message can also contain shell variables. Leave it intact
    // if this installation cannot enumerate skills.
    if let Ok(available) = skills(transport, Some(cwd)).await {
        let mut pending = names;
        for skill in available {
            if pending.remove(skill.name.as_str()) {
                input.push(UserInput::Skill {
                    name: skill.name,
                    path: skill.path,
                });
            }
        }
    }
}

fn server(row: &Value) -> CoreResult<ServerInfo> {
    let mut tools: Vec<_> = row["tools"]
        .as_object()
        .into_iter()
        .flat_map(|map| map.keys().cloned())
        .collect();
    tools.sort();
    Ok(ServerInfo {
        name: row["name"]
            .as_str()
            .ok_or_else(|| CoreError::internal("Missing MCP server name"))?
            .into(),
        auth: row["authStatus"].as_str().map(str::to_owned),
        status: row["runtimeStatus"].as_str().map(str::to_owned),
        tools,
        error: row["toolsError"].as_str().map(str::to_owned),
    })
}

async fn servers(transport: &Transport, thread_id: Option<&str>) -> CoreResult<Vec<ServerInfo>> {
    let mut cursor = None::<String>;
    let mut items = Vec::new();
    loop {
        let response = transport
            .request_value(
                "mcpServerStatus/list",
                json!({"threadId":thread_id, "cursor":cursor, "detail":"toolsAndAuthOnly"}),
                TIMEOUT,
            )
            .await?;
        let data = response["data"]
            .as_array()
            .ok_or_else(|| CoreError::internal("Invalid MCP status response"))?;
        for row in data {
            items.push(server(row)?);
        }
        let Some(next) = response["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
            break;
        };
        if cursor.as_deref() == Some(next) {
            return Err(CoreError::internal("Repeated MCP cursor"));
        }
        cursor = Some(next.into());
    }
    Ok(items)
}

pub async fn inspect(
    transport: &Transport,
    query: Inspection,
    thread_id: Option<&str>,
    cwd: Option<&str>,
    context: Option<ContextUsage>,
) -> CoreResult<InspectionResult> {
    Ok(match query {
        Inspection::Skills => InspectionResult::Skills {
            skills: skills(transport, cwd).await?,
        },
        Inspection::Mcp => InspectionResult::Mcp {
            servers: servers(transport, thread_id).await?,
        },
        Inspection::Status => {
            let mut windows = Vec::new();
            let mut error = None;
            match transport
                .request_value("account/rateLimits/read", json!({}), TIMEOUT)
                .await
            {
                Ok(reply) => {
                    for key in ["primary", "secondary"] {
                        let window = &reply["rateLimits"][key];
                        if !window.is_null() {
                            windows.push(serde_json::from_value(window.clone())?);
                        }
                    }
                }
                Err(e) => error = Some(e.to_string()),
            }
            InspectionResult::Status {
                context,
                windows,
                error,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_uses_last_request_not_cumulative_usage() {
        let value = json!({"tokenUsage":{"last":{"totalTokens":900},"total":{"totalTokens":8000},"modelContextWindow":1200}});
        let usage = ContextUsage::from_notification(&value).unwrap();
        assert_eq!((usage.used, usage.capacity), (900, Some(1200)));
        assert!(ContextUsage::from_notification(&json!({})).is_none());
    }

    #[test]
    fn inspection_exposes_only_tool_names_and_status() {
        let row = server(&json!({"name":"docs","authStatus":"oAuth","runtimeStatus":"connected","tools":{"lookup":{"description":"private"}},"httpUrl":"private"})).unwrap();
        assert_eq!(row.tools, ["lookup"]);
        assert!(!serde_json::to_string(&row).unwrap().contains("private"));
    }
}
