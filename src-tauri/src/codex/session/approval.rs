//! Only the owning turn can spend a prompt's random token. The WebView never
//! supplies protocol IDs, command lines, or permission grants in a decision.
use super::{Event, EventSink};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use uuid::Uuid;

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";
const PERMISSIONS: &str = "item/permissions/requestApproval";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    sandbox: Value,
    approval_policy: Value,
    reviewer: Value,
    active_permission_profile: Value,
}

impl Policy {
    pub(super) fn from_response(response: &Value) -> Option<Self> {
        let result = &response["result"];
        Some(Self {
            sandbox: result.get("sandbox")?.clone(),
            approval_policy: result.get("approvalPolicy")?.clone(),
            reviewer: result["approvalsReviewer"].clone(),
            active_permission_profile: result["activePermissionProfile"].clone(),
        })
    }
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub(in crate::codex) enum PromptKind {
    Command,
    Stdin,
    Files,
    Permissions,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    token: Uuid,
    kind: PromptKind,
    reason: Option<String>,
    cwd: Option<String>,
    details: String,
    grant_root: Option<String>,
    cancel_turn: bool,
    environment: Option<String>,
}

struct Pending {
    id: Value,
    item: String,
    allow: Value,
    decline: Value,
}

#[derive(Default)]
pub(super) struct Approvals {
    items: HashMap<String, Value>,
    pending: HashMap<Uuid, Pending>,
}

fn field(value: &Value, name: &str) -> Option<String> {
    value[name]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn requires_cancel(request: &Value) -> bool {
    request["params"]["availableDecisions"]
        .as_array()
        .is_some_and(|options| {
            options.iter().any(|v| v == "cancel") && !options.iter().any(|v| v == "decline")
        })
}

pub(super) fn reject(request: &Value) -> Value {
    let id = &request["id"];
    match request["method"].as_str() {
        Some(COMMAND) if requires_cancel(request) => {
            json!({"id":id,"result":{"decision":"cancel"}})
        }
        Some(COMMAND | FILES) => json!({"id":id,"result":{"decision":"decline"}}),
        Some(PERMISSIONS) => json!({"id":id,"result":{"permissions":{},"scope":"turn"}}),
        _ => json!({"id":id,"error":{"code":-32601,"message":"Unsupported request"}}),
    }
}

impl Approvals {
    pub(super) fn started(&mut self, item: &Value) {
        if matches!(
            item["type"].as_str(),
            Some("fileChange" | "commandExecution")
        ) && let Some(id) = field(item, "id")
        {
            self.items.insert(id, item.clone());
        }
    }

    // The file request references item/started for the paths and diff. Never
    // offer an approval button for a change whose scope we cannot show.
    pub(super) fn offer(&mut self, request: &Value) -> Option<Prompt> {
        let params = &request["params"];
        let item = field(params, "itemId")?;
        let source = self.items.get(&item).unwrap_or(&Value::Null);
        let mut cwd = field(params, "cwd").or_else(|| field(source, "cwd"));
        let mut grant_root = None;
        let mut allow = json!({"decision":"accept"});
        let (kind, details) = match request["method"].as_str()? {
            COMMAND => {
                if params["availableDecisions"]
                    .as_array()
                    .is_some_and(|d| !d.iter().any(|v| v == "accept"))
                {
                    return None;
                }
                let kind = match params["kind"].as_str() {
                    None | Some("command" | "humanCommand") => PromptKind::Command,
                    Some("writeStdin") => PromptKind::Stdin,
                    _ => return None,
                };
                if matches!(kind, PromptKind::Stdin) && field(params, "command").is_none() {
                    return None;
                }
                let mut details = field(params, "command")
                    .or_else(|| field(source, "command"))
                    .unwrap_or_default();
                if let Some(network) = params["networkApprovalContext"].as_object() {
                    field(&params["networkApprovalContext"], "host")?;
                    if !details.is_empty() {
                        details.push('\n');
                    }
                    details.push_str(&pretty(&json!(network)));
                } else if details.is_empty() || cwd.is_none() {
                    return None;
                }
                if !params["additionalPermissions"].is_null() {
                    details.push('\n');
                    details.push_str(&pretty(&params["additionalPermissions"]));
                }
                (kind, details)
            }
            FILES => {
                let changes = source["changes"].as_array().filter(|c| !c.is_empty())?;
                grant_root = field(params, "grantRoot");
                let mut details = Vec::new();
                for change in changes {
                    let path = field(change, "path")?;
                    let diff = change["diff"].as_str()?;
                    details.push(format!("{path}  {}\n{diff}", change["kind"]));
                }
                (PromptKind::Files, details.join("\n\n"))
            }
            PERMISSIONS => {
                let mut permissions = params["permissions"].as_object()?.clone();
                permissions.retain(|_, v| !v.is_null());
                if permissions.is_empty()
                    || !permissions.iter().all(|(k, v)| {
                        matches!(k.as_str(), "network" | "fileSystem") && v.is_object()
                    })
                {
                    return None;
                }
                cwd = Some(field(params, "cwd")?);
                allow = json!({"permissions":permissions,"scope":"turn"});
                (PromptKind::Permissions, pretty(&allow["permissions"]))
            }
            _ => return None,
        };
        let token = Uuid::new_v4();
        self.pending.insert(
            token,
            Pending {
                item,
                id: request["id"].clone(),
                allow,
                decline: reject(request),
            },
        );
        Some(Prompt {
            token,
            kind,
            reason: field(params, "reason"),
            cwd,
            details,
            grant_root,
            environment: field(params, "environmentId"),
            cancel_turn: requires_cancel(request),
        })
    }

    pub(super) fn decide(&mut self, token: Uuid, allow: bool, sink: &EventSink) -> Option<Value> {
        let request = self.pending.remove(&token)?;
        sink.send(Event::Resolved { token });
        Some(if allow {
            json!({"id":request.id,"result":request.allow})
        } else {
            request.decline
        })
    }

    pub(super) fn resolved(&mut self, id: &Value, sink: &EventSink) {
        self.clear(|request| request.id == *id, sink)
    }

    pub(super) fn completed(&mut self, item: &Value, sink: &EventSink) {
        if let Some(id) = item["id"].as_str() {
            self.items.remove(id);
            self.clear(|request| request.item == id, sink);
        }
    }

    pub(super) fn cancel(&mut self, sink: &EventSink) -> impl Iterator<Item = Value> {
        self.pending.drain().map(|(token, request)| {
            sink.send(Event::Resolved { token });
            request.decline
        })
    }

    fn clear(&mut self, matches: impl Fn(&Pending) -> bool, sink: &EventSink) {
        self.pending.retain(|&token, request| {
            if matches(request) {
                sink.send(Event::Resolved { token });
                false
            } else {
                true
            }
        });
    }
}
