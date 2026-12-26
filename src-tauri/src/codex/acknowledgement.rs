//! The history decoder tolerates partial objects and unknown statuses. A start
//! receipt needs positive evidence from a named Codex 0.179.0 response before
//! we can commit a thread ID or discard a draft or queue item.
use serde_json::Value;

pub(super) fn valid_start_result(method: &str, result: &Value) -> bool {
    match method {
        "thread/start" => thread_start(result),
        "turn/start" => turn(&result["turn"]),
        _ => true,
    }
}

fn identifier(value: &Value) -> bool {
    value.as_str().is_some_and(|id| {
        !id.is_empty() && !id.contains(char::is_whitespace) && !id.contains(char::is_control)
    })
}

fn turn(value: &Value) -> bool {
    identifier(&value["id"])
        && value["items"].as_array().is_some_and(|items| {
            items
                .iter()
                .all(|item| identifier(&item["id"]) && identifier(&item["type"]))
        })
        && matches!(
            value["status"].as_str(),
            Some("inProgress" | "completed" | "interrupted" | "failed")
        )
}

fn thread_start(result: &Value) -> bool {
    let thread = &result["thread"];
    let status = &thread["status"];
    let valid_status = match status["type"].as_str() {
        Some("notLoaded" | "idle" | "systemError") => true,
        Some("active") => status["activeFlags"]
            .as_array()
            .is_some_and(|flags| flags.iter().all(Value::is_string)),
        _ => false,
    };
    // Custom permission profiles need not map to a Relay preset. Check the
    // required fields without inferring a policy from an unfamiliar profile.
    valid_status
        && identifier(&thread["id"])
        && identifier(&thread["sessionId"])
        && thread["createdAt"].is_i64()
        && thread["updatedAt"].is_i64()
        && thread["ephemeral"].is_boolean()
        && thread
            .get("projectId")
            .is_some_and(|id| id.is_null() || id.is_string())
        && (thread["source"].is_string() || thread["source"].is_object())
        && ["cliVersion", "cwd", "modelProvider", "preview"]
            .iter()
            .all(|key| thread[key].is_string())
        && thread["turns"]
            .as_array()
            .is_some_and(|turns| turns.iter().all(turn))
        && ["cwd", "model", "modelProvider", "approvalsReviewer"]
            .iter()
            .all(|key| result[key].is_string())
        && (result["approvalPolicy"].is_string() || result["approvalPolicy"].is_object())
        && result["sandbox"]["type"].is_string()
}
