use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::core::errors::{CoreError, CoreResult, codes};
use crate::core::history::RequestOutcome;
use crate::core::model::{
    ApprovalChoice, ApprovalPreset, Attachment, CodexDefaults, CollaborationModeInfo, FileDiff,
    FileSearchResult, ModelInfo, PendingRequest, PendingRequestKind, PendingResponse,
    QuestionOption, ReasoningEffortOption, SubAgentState, ThreadGoal, ThreadMetadata, TimelineItem,
    TimelineItemKind, UserQuestion,
};

use super::protocol::{
    self, CommandExecutionRequestApprovalParams, FileChangeRequestApprovalParams,
    FilePatchUpdatedNotification, FileUpdateChange, Goal, ItemNotification,
    McpServerElicitationRequestParams, PermissionsRequestApprovalParams, RpcId,
    ServerRequestResolvedNotification, Thread, ThreadGoalClearedNotification,
    ThreadGoalUpdatedNotification, ThreadItem, ThreadNameUpdatedNotification, ThreadStatus,
    ThreadStatusChangedNotification, ToolRequestUserInputParams, Turn, TurnNotification, UserInput,
};

pub const COMMAND_DECISIONS: &[&str] = &["accept", "acceptForSession", "decline", "cancel"];
pub const FILE_CHANGE_DECISIONS: &[&str] = &["accept", "acceptForSession", "decline", "cancel"];
pub const PERMISSION_DECISIONS: &[&str] = &["accept", "acceptForSession", "decline"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningPart {
    Summary,
    Content,
}

#[derive(Debug, Clone)]
pub enum DeltaKind {
    Reply,
    Plan,
    Command,
}

#[derive(Debug, Clone)]
pub enum MappedThreadEvent {
    None,
    ItemUpsert {
        item: TimelineItem,
        envelope_start: Option<i64>,
    },
    ItemDelta {
        kind: DeltaKind,
        turn_id: String,
        item_id: String,
        delta: String,
    },
    ReasoningDelta {
        item_id: String,
        turn_id: String,
        part: ReasoningPart,
        delta: String,
    },
    FilePatch {
        item_id: String,
        turn_id: String,
        changes: Vec<FileUpdateChange>,
    },
    TurnStarted(Turn),
    TurnCompleted(Turn),
    TurnDiff {
        turn_id: String,
        diff: String,
    },
    PlanUpdated {
        turn_id: String,
        text: String,
    },
    ThreadStatus(ThreadStatus),
    TitleChanged(String),
    GoalChanged(Option<ThreadGoal>),
    PendingResolved(String),
    Compacted {
        turn_id: Option<String>,
    },
    Error {
        message: String,
        will_retry: bool,
    },
    Archived(bool),
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum IncomingServerRequest {
    Supported {
        pending: PendingRequest,
        raw_params: Value,
    },
    Unsupported,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

pub fn map_thread_metadata(thread: &Thread, archived: Option<bool>) -> ThreadMetadata {
    ThreadMetadata {
        id: thread.id.clone(),
        title: thread.name.clone(),
        preview: thread.preview.clone(),
        cwd: thread.cwd.clone(),
        model: thread.model.clone(),
        reasoning_effort: thread.reasoning_effort.clone(),
        created_at: thread.created_at.saturating_mul(1000),
        updated_at: thread
            .recency_at
            .unwrap_or(thread.updated_at)
            .saturating_mul(1000),
        parent_thread_id: thread.parent_thread_id.clone(),
        forked_from_id: thread.forked_from_id.clone(),
        agent_nickname: thread.agent_nickname.clone(),
        agent_role: thread.agent_role.clone(),
        status: thread
            .status
            .as_ref()
            .map(ThreadStatus::as_str)
            .unwrap_or("unknown")
            .to_string(),
        archived,
    }
}

pub(super) fn map_defaults(config: &Value) -> CodexDefaults {
    let profile = config["profile"]
        .as_str()
        .and_then(|name| config["profiles"].get(name));
    let get = |key: &str| {
        profile
            .and_then(|p| p.get(key))
            .filter(|v| !v.is_null())
            .unwrap_or(&config[key])
    };
    let text = |key| get(key).as_str().map(str::trim).filter(|s| !s.is_empty());

    // A custom permissions profile or granular policy has no exact Relay preset.
    // Keep the native policy even when we can describe it with a familiar label.
    let approval_preset = if get("default_permissions").is_null() {
        super::presets::approval_hint(
            text("sandbox_mode"),
            text("approval_policy"),
            text("approvals_reviewer"),
        )
    } else {
        None
    };
    CodexDefaults {
        model: text("model").map(str::to_owned),
        thinking: text("model_reasoning_effort").map(str::to_owned),
        approval_preset,
    }
}

pub(crate) fn thread_approval_hint(
    permissions: &protocol::ThreadPermissions,
) -> Option<ApprovalPreset> {
    super::presets::approval_hint(
        permissions
            .sandbox
            .get("type")
            .unwrap_or(&permissions.sandbox)
            .as_str(),
        permissions.approval_policy.as_str(),
        permissions.approvals_reviewer.as_str(),
    )
}

pub fn map_model(model: protocol::Model) -> ModelInfo {
    ModelInfo {
        id: model.id,
        model: model.model,
        display_name: model.display_name,
        description: model.description,
        default_reasoning_effort: model.default_reasoning_effort,
        supported_reasoning_efforts: model
            .supported_reasoning_efforts
            .into_iter()
            .map(|option| ReasoningEffortOption {
                reasoning_effort: option.reasoning_effort,
                description: option.description,
            })
            .collect(),
        is_default: model.is_default,
        hidden: model.hidden,
        supports_images: model.input_modalities.iter().any(|kind| kind == "image"),
    }
}

pub fn map_collaboration_mode(mask: protocol::CollaborationModeMask) -> CollaborationModeInfo {
    CollaborationModeInfo {
        name: mask.name,
        mode: mask.mode,
        model: mask.model,
        reasoning_effort: mask.reasoning_effort,
    }
}

pub fn map_file_search_result(
    result: protocol::FuzzyFileSearchResult,
    root: String,
    path: String,
    absolute_path: String,
) -> FileSearchResult {
    FileSearchResult {
        path,
        absolute_path,
        file_name: result.file_name,
        root,
        match_type: result.match_type,
        score: i64::from(result.score),
        indices: result.indices,
    }
}

pub fn map_goal(goal: Goal) -> ThreadGoal {
    ThreadGoal {
        thread_id: goal.thread_id,
        objective: goal.objective,
        status: goal.status,
        token_budget: goal.token_budget,
        tokens_used: goal.tokens_used,
        time_used_seconds: goal.time_used_seconds,
        created_at: goal.created_at,
        updated_at: goal.updated_at,
    }
}

pub fn map_history(thread: &Thread) -> Vec<TimelineItem> {
    let mut items = Vec::new();
    for turn in thread.turns() {
        items.extend(map_turn_items(turn));
    }
    items
}

pub fn map_turn_items(turn: &Turn) -> Vec<TimelineItem> {
    let created_at = turn.started_at.unwrap_or(0).saturating_mul(1000);
    turn.items
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|item| map_timed_item(&turn.id, item, None, created_at))
        .collect()
}

pub(super) fn map_timed_item(
    turn_id: &str,
    timed: &protocol::TimedItem,
    envelope_start: Option<i64>,
    turn_start: i64,
) -> TimelineItem {
    let start = envelope_start.or(timed.started_at_ms).unwrap_or(turn_start);
    map_item(turn_id, &timed.body, start)
}

pub fn map_item(turn_id: &str, item: &ThreadItem, created_at: i64) -> TimelineItem {
    TimelineItem {
        id: item.id().to_string(),
        turn_id: Some(turn_id.to_string()),
        created_at,
        phase: match item {
            ThreadItem::AgentMessage { phase, .. } => phase.clone(),
            _ => None,
        },
        kind: map_item_kind(item),
    }
}

fn map_item_kind(item: &ThreadItem) -> TimelineItemKind {
    match item {
        ThreadItem::UserMessage {
            id,
            content,
            client_id,
        } => {
            let mut text_parts = Vec::new();
            let mut attachments = Vec::new();
            for (index, input) in content.iter().flatten().enumerate() {
                match input {
                    UserInput::Text { text, .. } => text_parts.push(text.clone()),
                    UserInput::LocalImage { path, .. } | UserInput::LocalAudio { path } => {
                        attachments.push(media_attachment(
                            id,
                            index,
                            path,
                            matches!(input, UserInput::LocalAudio { .. }),
                        ));
                    }
                    UserInput::Image { url, .. } | UserInput::Audio { url, .. } => {
                        attachments.push(media_attachment(
                            id,
                            index,
                            url.as_deref().unwrap_or_default(),
                            matches!(input, UserInput::Audio { .. }),
                        ));
                    }
                    UserInput::Skill { name, .. } => {
                        let token = format!("${name}");
                        if !text_parts
                            .iter()
                            .any(|s| s.split_whitespace().any(|word| word == token))
                        {
                            text_parts.push(token);
                        }
                    }
                    UserInput::Mention { name, .. } => {
                        text_parts.push(format!(
                            "@{}",
                            display_name(name).unwrap_or_else(|| "file".into())
                        ));
                    }
                }
            }
            let mut text = text_parts.join("\n");
            // Non-image files sent by build_user_input are trailing markers.
            // Restore them as chips, keeping their filesystem paths out of prose.
            let mut files = Vec::new();
            while let Some((start, name, path)) = trailing_attachment(&text) {
                files.push(Attachment {
                    id: format!("file-{id}-{}", files.len()),
                    path,
                    name: Some(display_name(name).unwrap_or_else(|| "file".into())),
                    // An explicit path marker is never a localImage, even for
                    // a directory with an image-like name.
                    mime_type: Some("application/octet-stream".into()),
                });
                text.truncate(start);
            }
            files.reverse();
            files.append(&mut attachments);
            TimelineItemKind::UserMessage {
                client_id: client_id.clone(),
                text,
                attachments: files,
            }
        }
        ThreadItem::AgentMessage { text, .. } => TimelineItemKind::AssistantMessage {
            text: text.clone().unwrap_or_default(),
        },
        ThreadItem::Reasoning {
            summary, content, ..
        } => TimelineItemKind::Reasoning {
            summary: summary.join("\n"),
            content: content.join("\n"),
        },
        ThreadItem::CommandExecution {
            command,
            cwd,
            status,
            aggregated_output,
            exit_code,
            duration_ms,
            ..
        } => TimelineItemKind::CommandExecution {
            command: command.clone(),
            cwd: cwd.clone(),
            status: status.clone(),
            output: aggregated_output.clone(),
            exit_code: *exit_code,
            duration_ms: *duration_ms,
        },
        ThreadItem::FileChange {
            changes, status, ..
        } => TimelineItemKind::FileChange {
            files: map_changes(changes.as_deref().unwrap_or_default()),
            status: status.clone(),
        },
        ThreadItem::McpToolCall {
            server,
            tool,
            arguments,
            status,
            result,
            error,
            ..
        } => TimelineItemKind::McpToolCall {
            server: server.clone(),
            tool: tool.clone(),
            arguments_json: serde_json::to_string(arguments).unwrap_or_else(|_| "null".into()),
            status: status.clone(),
            result_json: result
                .as_ref()
                .and_then(|value| serde_json::to_string_pretty(value).ok()),
            error: error.as_ref().map(|value| value.message.clone()),
        },
        ThreadItem::FunctionCallOutput {
            name,
            namespace,
            output,
            ..
        } => TimelineItemKind::DynamicToolCall {
            tool: name.clone(),
            namespace: namespace.clone(),
            arguments_json: String::new(),
            status: "completed".into(),
            output_json: match output {
                Some(Value::String(text)) => Some(text.clone()),
                Some(Value::Array(parts)) => Some(
                    parts
                        .iter()
                        .filter(|part| part["type"] == "input_text")
                        .filter_map(|part| part["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                _ => None,
            },
            success: None,
        },
        ThreadItem::DynamicToolCall {
            tool,
            namespace,
            arguments,
            status,
            content_items,
            success,
            ..
        } => TimelineItemKind::DynamicToolCall {
            tool: tool.clone(),
            namespace: namespace.clone(),
            arguments_json: serde_json::to_string(arguments).unwrap_or_else(|_| "null".into()),
            status: status.clone(),
            output_json: content_items
                .as_ref()
                .and_then(|value| serde_json::to_string_pretty(value).ok()),
            success: *success,
        },
        ThreadItem::Plan { text, .. } => TimelineItemKind::Plan {
            text: text.clone().unwrap_or_default(),
        },
        ThreadItem::ContextCompaction { .. } => TimelineItemKind::ContextCompaction,
        ThreadItem::CollabAgentToolCall {
            tool,
            status,
            prompt,
            model,
            reasoning_effort,
            receiver_thread_ids,
            agents_states,
            ..
        } => TimelineItemKind::SubAgentActivity {
            child_thread_id: receiver_thread_ids.first().cloned().unwrap_or_default(),
            tool: tool.clone(),
            status: status.clone(),
            prompt: prompt.clone(),
            model: model.clone(),
            reasoning_effort: reasoning_effort.clone(),
            agents: {
                receiver_thread_ids
                    .iter()
                    .chain(agents_states.keys())
                    .filter(|id| !id.is_empty())
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .map(|id| {
                        let state = agents_states.get(id);
                        SubAgentState {
                            name: None,
                            thread_id: id.clone(),
                            status: state.map(|s| s.status.clone()).unwrap_or_default(),
                            message: state.and_then(|s| s.message.clone()),
                        }
                    })
                    .collect()
            },
        },
        ThreadItem::SubAgentActivity {
            kind,
            agent_thread_id,
            agent_path,
            model,
            reasoning_effort,
            ..
        } => TimelineItemKind::SubAgentActivity {
            child_thread_id: agent_thread_id.clone(),
            tool: kind.clone(),
            status: kind.clone(),
            prompt: None,
            model: model.clone(),
            reasoning_effort: reasoning_effort.clone(),
            agents: vec![SubAgentState {
                name: agent_path.clone(),
                thread_id: agent_thread_id.clone(),
                status: kind.clone(),
                message: None,
            }],
        },
        ThreadItem::WebSearch {
            query,
            results,
            status,
            error,
            ..
        } => TimelineItemKind::McpToolCall {
            server: "webSearch".to_string(),
            tool: "search".to_string(),
            arguments_json: json!({ "query": query }).to_string(),
            status: if error.is_some() {
                "failed".into()
            } else {
                status.clone().unwrap_or_else(|| "completed".into())
            },
            result_json: results
                .as_ref()
                .and_then(|value| serde_json::to_string_pretty(value).ok()),
            error: error
                .as_ref()
                .and_then(|e| e["message"].as_str().or_else(|| e.as_str()))
                .map(str::to_owned),
        },
        ThreadItem::ImageView { path, .. } => TimelineItemKind::Image { path: path.clone() },
        ThreadItem::ImageGeneration {
            saved_path, status, ..
        } => {
            if let Some(path) = saved_path {
                TimelineItemKind::Image { path: path.clone() }
            } else {
                TimelineItemKind::Unknown {
                    item_type: format!("imageGeneration:{status}"),
                }
            }
        }
        ThreadItem::Unknown => TimelineItemKind::Unknown {
            item_type: "unknown".to_string(),
        },
    }
}

pub fn map_changes(changes: &[FileUpdateChange]) -> Vec<FileDiff> {
    use protocol::PatchChangeKind;

    changes
        .iter()
        .map(|change| {
            let (kind, move_path) = match &change.kind {
                PatchChangeKind::Add => ("add", None),
                PatchChangeKind::Delete => ("delete", None),
                PatchChangeKind::Update { move_path } => {
                    let kind = if move_path.is_some() {
                        "move"
                    } else {
                        "update"
                    };
                    (kind, move_path.clone())
                }
                PatchChangeKind::Unknown => ("unknown", None),
            };
            FileDiff {
                path: change.path.clone(),
                move_path,
                kind: kind.into(),
                diff: change.diff.clone(),
            }
        })
        .collect()
}

// Only notifications decoded as history updates may be replaced by thread/read.
// Unknown methods and new control messages default to ordered delivery.
pub(crate) enum HistoryUpdate {
    ItemStarted,
    ItemCompleted,
    ItemDelta(DeltaKind),
    ReasoningDelta(ReasoningPart),
    FilePatch,
    PlanUpdated,
}

pub(crate) fn history_update(method: &str) -> Option<HistoryUpdate> {
    Some(match method {
        "item/started" => HistoryUpdate::ItemStarted,
        "item/completed" => HistoryUpdate::ItemCompleted,
        "item/agentMessage/delta" => HistoryUpdate::ItemDelta(DeltaKind::Reply),
        "item/plan/delta" => HistoryUpdate::ItemDelta(DeltaKind::Plan),
        "item/commandExecution/outputDelta" => HistoryUpdate::ItemDelta(DeltaKind::Command),
        "item/reasoning/summaryTextDelta" => HistoryUpdate::ReasoningDelta(ReasoningPart::Summary),
        "item/reasoning/textDelta" => HistoryUpdate::ReasoningDelta(ReasoningPart::Content),
        "item/fileChange/patchUpdated" => HistoryUpdate::FilePatch,
        "turn/plan/updated" => HistoryUpdate::PlanUpdated,
        _ => return None,
    })
}

fn map_history_update(update: HistoryUpdate, params: &Value) -> CoreResult<MappedThreadEvent> {
    Ok(match update {
        HistoryUpdate::ItemStarted | HistoryUpdate::ItemCompleted => {
            let mut notification: ItemNotification = serde_json::from_value(params.clone())?;
            // Codex can send the same status-less webSearch item at both edges.
            // The event determines progress, while explicit failures win.
            if let ThreadItem::WebSearch { status, .. } = &mut notification.item.body
                && status.as_deref() != Some("failed")
            {
                *status = Some(if matches!(update, HistoryUpdate::ItemStarted) {
                    "inProgress".into()
                } else {
                    "completed".into()
                });
            }
            if !notification.item.body.has_body() {
                return Err(crate::core::history::incomplete(
                    "Missing notified item body",
                ));
            }
            // A completion time is not a start. The runtime supplies the
            // turn fallback when neither start timestamp was recorded.
            MappedThreadEvent::ItemUpsert {
                item: map_timed_item(
                    &notification.turn_id,
                    &notification.item,
                    notification.started_at_ms,
                    0,
                ),
                envelope_start: notification.started_at_ms,
            }
        }
        HistoryUpdate::ItemDelta(kind) => {
            let notification: protocol::DeltaNotification = serde_json::from_value(params.clone())?;
            MappedThreadEvent::ItemDelta {
                kind,
                turn_id: notification.turn_id,
                item_id: notification.item_id,
                delta: notification.delta,
            }
        }
        HistoryUpdate::ReasoningDelta(part) => {
            let notification: protocol::ReasoningDeltaNotification =
                serde_json::from_value(params.clone())?;
            MappedThreadEvent::ReasoningDelta {
                item_id: notification.item_id,
                turn_id: notification.turn_id,
                part,
                delta: notification.delta,
            }
        }
        HistoryUpdate::FilePatch => {
            let notification: FilePatchUpdatedNotification =
                serde_json::from_value(params.clone())?;
            MappedThreadEvent::FilePatch {
                item_id: notification.item_id,
                turn_id: notification.turn_id,
                changes: notification.changes,
            }
        }
        HistoryUpdate::PlanUpdated => {
            let notification: protocol::TurnPlanUpdatedNotification =
                serde_json::from_value(params.clone())?;
            let mut text = notification.explanation.unwrap_or_default();
            if !text.trim().is_empty() && !notification.plan.is_empty() {
                text.push_str("\n\n");
            }
            for (index, step) in notification.plan.iter().enumerate() {
                if index > 0 {
                    text.push('\n');
                }
                let marker = if step.status == "completed" { "x" } else { " " };
                text.push_str(&format!("- [{marker}] {}", step.step));
            }
            MappedThreadEvent::PlanUpdated {
                turn_id: notification.turn_id,
                text,
            }
        }
    })
}

pub fn map_notification(method: &str, params: &Value) -> CoreResult<MappedThreadEvent> {
    if let Some(update) = history_update(method) {
        return map_history_update(update, params);
    }
    Ok(match method {
        // This aggregate is not replayed by thread/read. Keep it on the
        // ordered control stream, outside the replaceable history updates.
        "turn/diff/updated" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                turn_id: String,
                diff: String,
            }
            let Params { turn_id, diff } = serde_json::from_value(params.clone())?;
            MappedThreadEvent::TurnDiff { turn_id, diff }
        }
        "turn/started" => {
            let notification: TurnNotification = serde_json::from_value(params.clone())?;
            MappedThreadEvent::TurnStarted(notification.turn)
        }
        "turn/completed" => {
            let notification: TurnNotification = serde_json::from_value(params.clone())?;
            MappedThreadEvent::TurnCompleted(notification.turn)
        }
        "thread/status/changed" => {
            let notification: ThreadStatusChangedNotification =
                serde_json::from_value(params.clone())?;
            MappedThreadEvent::ThreadStatus(notification.status)
        }
        "thread/name/updated" => {
            let notification: ThreadNameUpdatedNotification =
                serde_json::from_value(params.clone())?;
            notification
                .thread_name
                .filter(|name| !name.trim().is_empty())
                .map(MappedThreadEvent::TitleChanged)
                .unwrap_or(MappedThreadEvent::None)
        }
        "thread/goal/updated" => {
            let notification: ThreadGoalUpdatedNotification =
                serde_json::from_value(params.clone())?;
            MappedThreadEvent::GoalChanged(Some(map_goal(notification.goal)))
        }
        "thread/goal/cleared" => {
            let _: ThreadGoalClearedNotification = serde_json::from_value(params.clone())?;
            MappedThreadEvent::GoalChanged(None)
        }
        "thread/compacted" => {
            #[derive(serde::Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct Params {
                #[serde(default)]
                turn_id: Option<String>,
            }
            let p: Params = serde_json::from_value(params.clone())?;
            MappedThreadEvent::Compacted { turn_id: p.turn_id }
        }
        "serverRequest/resolved" => {
            let notification: ServerRequestResolvedNotification =
                serde_json::from_value(params.clone())?;
            MappedThreadEvent::PendingResolved(notification.request_id.to_string())
        }
        "error" => {
            let notification: protocol::ErrorNotification = serde_json::from_value(params.clone())?;
            MappedThreadEvent::Error {
                message: notification.error.message,
                will_retry: notification.will_retry,
            }
        }
        "thread/archived" => MappedThreadEvent::Archived(true),
        "thread/unarchived" => MappedThreadEvent::Archived(false),
        _ => MappedThreadEvent::None,
    })
}

pub fn map_server_request(
    request_id: &RpcId,
    method: &str,
    params: &Value,
) -> CoreResult<IncomingServerRequest> {
    let created_at = now_ms();
    let pending = match method {
        "item/commandExecution/requestApproval" => {
            let params: CommandExecutionRequestApprovalParams =
                serde_json::from_value(params.clone())?;
            let decisions = match params.available_decisions.as_deref() {
                Some(values) => values
                    .iter()
                    .enumerate()
                    .map(|(index, value)| command_choice(index, value))
                    .collect::<CoreResult<_>>()?,
                None => standard_choices(COMMAND_DECISIONS),
            };
            PendingRequest {
                request_id: request_id.to_string(),
                created_at,
                kind: PendingRequestKind::CommandApproval {
                    item_id: params.item_id,
                    turn_id: params.turn_id,
                    command: params.command.unwrap_or_default(),
                    cwd: params.cwd,
                    reason: params.reason,
                    decisions,
                },
            }
        }
        "item/fileChange/requestApproval" => {
            let params: FileChangeRequestApprovalParams = serde_json::from_value(params.clone())?;
            PendingRequest {
                request_id: request_id.to_string(),
                created_at,
                kind: PendingRequestKind::FileChangeApproval {
                    item_id: params.item_id,
                    turn_id: params.turn_id,
                    reason: params.reason,
                    grant_root: params.grant_root,
                    decisions: standard_choices(FILE_CHANGE_DECISIONS),
                },
            }
        }
        "item/permissions/requestApproval" => {
            let params: PermissionsRequestApprovalParams = serde_json::from_value(params.clone())?;
            PendingRequest {
                request_id: request_id.to_string(),
                created_at,
                kind: PendingRequestKind::PermissionsApproval {
                    item_id: params.item_id,
                    turn_id: params.turn_id,
                    cwd: params.cwd,
                    reason: params.reason,
                    permissions_json: serde_json::to_string(&params.permissions)
                        .unwrap_or_else(|_| "null".into()),
                    decisions: standard_choices(PERMISSION_DECISIONS),
                },
            }
        }
        "item/tool/requestUserInput" => {
            let params: ToolRequestUserInputParams = serde_json::from_value(params.clone())?;
            PendingRequest {
                request_id: request_id.to_string(),
                created_at,
                kind: PendingRequestKind::UserInput {
                    item_id: params.item_id,
                    turn_id: params.turn_id,
                    questions: params
                        .questions
                        .into_iter()
                        .map(|question| UserQuestion {
                            id: question.id,
                            header: question.header,
                            question: question.question,
                            options: question
                                .options
                                .unwrap_or_default()
                                .into_iter()
                                .map(|option| QuestionOption {
                                    label: option.label,
                                    description: option.description,
                                })
                                .collect(),
                            is_other: question.is_other,
                            is_secret: question.is_secret,
                        })
                        .collect(),
                    is_blocking: params.is_blocking,
                },
            }
        }
        "mcpServer/elicitation/request" => {
            let params: McpServerElicitationRequestParams = serde_json::from_value(params.clone())?;
            let message = params
                .message
                .or(params.description)
                .or(params.title)
                .unwrap_or_else(|| "MCP server requests input".to_string());
            PendingRequest {
                request_id: request_id.to_string(),
                created_at,
                kind: PendingRequestKind::McpElicitation {
                    server_name: params.server_name,
                    mode: params.mode,
                    message,
                    schema_json: params
                        .requested_schema
                        .and_then(|value| serde_json::to_string(&value).ok()),
                    url: params.url,
                    elicitation_id: params.elicitation_id,
                },
            }
        }
        _ => return Ok(IncomingServerRequest::Unsupported),
    };
    Ok(IncomingServerRequest::Supported {
        pending,
        raw_params: params.clone(),
    })
}

fn decision_outcome(decision: &str) -> RequestOutcome {
    match decision {
        "accept" => RequestOutcome::Accepted,
        "acceptForSession" => RequestOutcome::AcceptedForSession,
        "acceptWithExecpolicyAmendment" => RequestOutcome::AcceptedWithRule,
        "applyNetworkPolicyAmendment" => RequestOutcome::NetworkRule,
        "decline" => RequestOutcome::Declined,
        "cancel" => RequestOutcome::Cancelled,
        _ => RequestOutcome::Resolved,
    }
}

// Derive the safe history outcome from the same validated choice as the
// wire payload. The runtime records it only after a successful response.
pub fn build_server_response(
    pending: &PendingRequest,
    raw_params: &Value,
    response: PendingResponse,
) -> CoreResult<(Value, RequestOutcome)> {
    match (&pending.kind, response) {
        (
            PendingRequestKind::CommandApproval { decisions, .. },
            PendingResponse::Approval { decision },
        ) => {
            let index = decisions
                .iter()
                .position(|choice| choice.id == decision)
                .ok_or_else(|| CoreError::invalid_request("Unknown approval choice"))?;
            // Preserve the exact value at the offered position, including fields
            // Relay does not interpret. Only absent lists use the protocol defaults.
            let outcome = decision_outcome(&decisions[index].kind);
            if let Some(values) = raw_params
                .get("availableDecisions")
                .and_then(Value::as_array)
            {
                let value = values
                    .get(index)
                    .ok_or_else(|| CoreError::invalid_request("Missing approval choice"))?;
                Ok((json!({ "decision": value }), outcome))
            } else {
                Ok((json!({ "decision": decision }), outcome))
            }
        }
        (PendingRequestKind::FileChangeApproval { .. }, PendingResponse::Approval { decision }) => {
            if !FILE_CHANGE_DECISIONS.contains(&decision.as_str()) {
                return Err(CoreError::new(
                    codes::INVALID_REQUEST,
                    format!("Unsupported approval decision: {decision}"),
                ));
            }
            Ok((json!({ "decision": decision }), decision_outcome(&decision)))
        }
        (
            PendingRequestKind::PermissionsApproval { .. },
            PendingResponse::Permissions { decision, scope },
        ) => {
            if !PERMISSION_DECISIONS.contains(&decision.as_str()) {
                return Err(CoreError::new(
                    codes::INVALID_REQUEST,
                    format!("Unsupported permission decision: {decision}"),
                ));
            }
            let granted = if decision == "decline" {
                json!({})
            } else {
                raw_params
                    .get("permissions")
                    .cloned()
                    .unwrap_or_else(|| json!({}))
            };
            let grant_scope = if decision == "acceptForSession" {
                "session"
            } else {
                scope.as_deref().unwrap_or("turn")
            };
            let outcome = if decision != "decline" && grant_scope == "session" {
                RequestOutcome::AcceptedForSession
            } else {
                decision_outcome(&decision)
            };
            Ok((
                json!({
                    "permissions": granted,
                    "scope": grant_scope
                }),
                outcome,
            ))
        }
        (
            PendingRequestKind::UserInput { questions, .. },
            PendingResponse::UserInput { answers },
        ) => {
            let mut answer_map = serde_json::Map::new();
            for answer in answers {
                if !questions
                    .iter()
                    .any(|question| question.id == answer.question_id)
                {
                    return Err(CoreError::new(
                        codes::QUESTION_INVALID_RESPONSE,
                        format!("Unknown question id: {}", answer.question_id),
                    ));
                }
                answer_map.insert(answer.question_id, json!({ "answers": answer.answers }));
            }
            Ok((json!({ "answers": answer_map }), RequestOutcome::Answered))
        }
        (
            PendingRequestKind::McpElicitation { .. },
            PendingResponse::Elicitation {
                action,
                content_json,
                meta_json,
            },
        ) => {
            if !["accept", "decline", "cancel"].contains(&action.as_str()) {
                return Err(CoreError::invalid_request(format!(
                    "Unsupported elicitation action: {action}"
                )));
            }
            let content = match content_json {
                Some(value) if !value.trim().is_empty() => serde_json::from_str::<Value>(&value)?,
                _ => Value::Null,
            };
            let meta = match meta_json {
                Some(value) if !value.trim().is_empty() => serde_json::from_str::<Value>(&value)?,
                _ => Value::Null,
            };
            Ok((
                json!({
                    "action": action,
                    "content": content,
                    "_meta": meta
                }),
                decision_outcome(&action),
            ))
        }
        _ => Err(CoreError::invalid_request(
            "Response kind does not match the pending request",
        )),
    }
}

fn trailing_attachment(text: &str) -> Option<(usize, &str, String)> {
    // Older Relay versions wrote literal line breaks in Unix paths. Locate
    // the opening marker first instead of assuming it starts on the last line.
    let text = text.trim_end_matches(['\r', '\n']).strip_suffix(']')?;
    let (prefix, marker) = text.rsplit_once("\n[Attachment: ").or_else(|| {
        text.strip_prefix("[Attachment: ")
            .map(|marker| ("", marker))
    })?;
    if marker.contains("]\n") || marker.contains("]\r\n") {
        return None;
    }
    // Relay writes an absolute path. Both the name and path can contain " at ".
    for (index, delimiter) in marker.match_indices(" at ") {
        let path = &marker[index + delimiter.len()..];
        if marker[..index].trim().is_empty() {
            continue;
        }
        let decoded = path
            .starts_with('"')
            .then(|| serde_json::from_str::<String>(path).ok())
            .flatten();
        let path = decoded.as_deref().unwrap_or(path);
        if path.starts_with('/')
            || path.starts_with(r"\\")
            || matches!(path.as_bytes(), [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic())
            || path.starts_with("https://")
            || path.starts_with("http://")
        {
            return Some((
                prefix.trim_end_matches('\r').len(),
                &marker[..index],
                path.to_owned(),
            ));
        }
    }
    None
}

fn media_attachment(id: &str, index: usize, path: &str, audio: bool) -> Attachment {
    let kind = if audio { "audio" } else { "image" };
    Attachment {
        id: format!("{kind}-{id}-{index}"),
        path: path.to_owned(),
        name: Some(display_name(path).unwrap_or_else(|| kind.into())),
        mime_type: Some(format!("{kind}/*")),
    }
}

pub(crate) fn display_name(value: &str) -> Option<String> {
    let value = value.trim();
    if value
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("data:") || s.eq_ignore_ascii_case("blob:"))
    {
        return None;
    }
    let name = if let Some((_, url)) = value.split_once("://") {
        let (_, path) = url.split(['?', '#']).next()?.split_once('/')?;
        percent_encoding::percent_decode_str(path.rsplit('/').next()?).decode_utf8_lossy()
    } else {
        // '#' and '?' can be part of a local directory or basename.
        std::borrow::Cow::Borrowed(value)
    };
    let name = name.rsplit(['/', '\\']).next()?.trim();
    (!matches!(name, "" | "." | "..") && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

pub fn file_name(path: &str) -> Option<String> {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(ToOwned::to_owned)
}

fn standard_choices(names: &[&str]) -> Vec<ApprovalChoice> {
    names
        .iter()
        .map(|&name| ApprovalChoice {
            id: name.into(),
            kind: name.into(),
            description: None,
        })
        .collect()
}

fn command_choice(index: usize, value: &Value) -> CoreResult<ApprovalChoice> {
    let (kind, description) = match value {
        Value::String(name) => (name, None),
        Value::Object(fields) if fields.len() == 1 => {
            let (name, proposal) = fields.iter().next().unwrap();
            let detail = proposal
                .get("execpolicy_amendment")
                .or_else(|| proposal.get("network_policy_amendment"))
                .unwrap_or(proposal);
            (name, Some(detail.to_string()))
        }
        _ => return Err(CoreError::invalid_request("Invalid approval choice")),
    };
    Ok(ApprovalChoice {
        id: format!("choice-{index}"),
        kind: kind.clone(),
        description,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_changes_keep_rename_targets_without_a_patch_and_read_legacy_records() {
        let changes: Vec<FileUpdateChange> = serde_json::from_value(json!([{
            "path": "old.rs",
            "kind": { "type": "update", "move_path": "src/new.rs" },
            "diff": ""
        }]))
        .unwrap();
        assert_eq!(
            serde_json::to_value(map_changes(&changes)).unwrap(),
            json!([{ "path": "old.rs", "movePath": "src/new.rs", "kind": "move", "diff": "" }])
        );

        let old = json!({ "path": "old.rs", "kind": "move", "diff": "" });
        let record: FileDiff = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(record).unwrap(), old);
    }

    #[test]
    fn a_model_reads_images_unless_codex_says_otherwise() {
        for (modalities, expected) in [
            (Some(vec!["text", "image"]), true),
            (Some(vec!["text"]), false),
            // An older Codex does not report them.
            (None, true),
        ] {
            let mut model = serde_json::json!({ "id": "m", "model": "m" });
            if let Some(modalities) = &modalities {
                model["inputModalities"] = serde_json::json!(modalities);
            }
            let model: protocol::Model = serde_json::from_value(model).unwrap();
            assert_eq!(map_model(model).supports_images, expected, "{modalities:?}");
        }
    }

    #[test]
    fn configured_model_and_effort_are_independent_of_catalog_defaults() {
        let config = json!({
            "model": "base", "model_reasoning_effort": "medium", "profile": "work",
            "profiles": { "work": { "model": "project", "model_reasoning_effort": "xhigh" } },
            "sandbox_mode": "read-only", "approval_policy": "on-request"
        });
        let defaults = map_defaults(&config);
        assert_eq!(defaults.model.as_deref(), Some("project"));
        assert_eq!(defaults.thinking.as_deref(), Some("xhigh"));
        assert_eq!(defaults.approval_preset, Some(ApprovalPreset::ReadOnly));
        assert_eq!(map_defaults(&json!({})), CodexDefaults::default());
        let custom =
            json!({"sandbox_mode": "workspace-write", "approval_policy": {"granular": {}}});
        assert!(map_defaults(&custom).approval_preset.is_none());
    }

    #[test]
    fn thread_permissions_are_only_labeled_for_recognized_policies() {
        let mut permissions = protocol::ThreadPermissions {
            sandbox: json!({"type": "workspaceWrite", "networkAccess": false}),
            approval_policy: json!("on-request"),
            approvals_reviewer: json!("auto_review"),
        };
        assert_eq!(
            thread_approval_hint(&permissions),
            Some(ApprovalPreset::AutoReview)
        );
        permissions.approval_policy = json!({"granular": {}});
        assert!(thread_approval_hint(&permissions).is_none());
    }

    #[test]
    fn overflow_only_sheds_known_history_updates() {
        for method in [
            "item/commandExecution/outputDelta",
            "item/completed",
            "turn/plan/updated",
        ] {
            assert!(history_update(method).is_some(), "{method}");
        }
        for method in [
            "serverRequest/resolved",
            "turn/completed",
            "thread/status/changed",
            "error",
            "item/newControlMethod",
        ] {
            assert!(history_update(method).is_none(), "{method}");
        }
    }

    #[test]
    fn web_search_reports_progress_completion_and_failures() {
        for (method, status, error, expected) in [
            ("item/started", None, None, "inProgress"),
            ("item/completed", None, None, "completed"),
            ("item/completed", Some("failed"), None, "failed"),
            ("item/completed", None, Some("timeout"), "failed"),
        ] {
            let params = json!({
                "threadId": "t", "turnId": "turn",
                "item": {"id":"w", "type":"webSearch", "query":"q", "status":status, "error":error}
            });
            let MappedThreadEvent::ItemUpsert { item, .. } =
                map_notification(method, &params).unwrap()
            else {
                panic!("missing item");
            };
            assert!(matches!(item.kind, TimelineItemKind::McpToolCall {
                status, error: message, ..
            } if status == expected && message.as_deref() == error));
        }
    }

    #[test]
    fn maps_command_execution_item() {
        let value = json!({
            "type": "commandExecution",
            "id": "item-1",
            "command": "cargo test",
            "cwd": "/tmp/project",
            "status": "completed",
            "aggregatedOutput": "ok",
            "exitCode": 0,
            "commandActions": []
        });
        let item: ThreadItem = serde_json::from_value(value).unwrap();
        let mapped = map_item("turn-1", &item, 42);
        assert_eq!(mapped.id, "item-1");
        assert_eq!(mapped.created_at, 42);
        assert!(matches!(
            mapped.kind,
            TimelineItemKind::CommandExecution {
                exit_code: Some(0),
                ..
            }
        ));
    }

    #[test]
    fn unknown_item_type_is_not_fatal() {
        let value = json!({"type": "futureItem", "id": "future-1", "payload": true});
        let item: ThreadItem = serde_json::from_value(value).unwrap();
        assert!(matches!(item, ThreadItem::Unknown));
        assert!(matches!(
            map_item("turn-1", &item, 0).kind,
            TimelineItemKind::Unknown { .. }
        ));
    }

    #[test]
    fn maps_command_approval_and_response() {
        let params = json!({
            "threadId": "thread-1",
            "turnId": "turn-1",
            "itemId": "item-1",
            "command": "rm -rf target",
            "cwd": "/tmp/project",
            "reason": "cleanup"
        });
        let incoming = map_server_request(
            &RpcId::Number(7),
            "item/commandExecution/requestApproval",
            &params,
        )
        .unwrap();
        let IncomingServerRequest::Supported { pending, .. } = incoming else {
            panic!("expected supported");
        };
        let (response, outcome) = build_server_response(
            &pending,
            &params,
            PendingResponse::Approval {
                decision: "accept".into(),
            },
        )
        .unwrap();
        assert_eq!(outcome, RequestOutcome::Accepted);
        assert_eq!(response, json!({"decision": "accept"}));
    }

    #[test]
    fn maps_user_input_request() {
        let params = json!({
            "threadId": "thread-1",
            "turnId": "turn-1",
            "itemId": "item-1",
            "isBlocking": true,
            "questions": [{
                "id": "q1",
                "header": "Target",
                "question": "Which target?",
                "options": [{"label": "dev", "description": "Development"}]
            }]
        });
        let incoming =
            map_server_request(&RpcId::Number(9), "item/tool/requestUserInput", &params).unwrap();
        let IncomingServerRequest::Supported { pending, .. } = incoming else {
            panic!("expected supported");
        };
        assert!(matches!(pending.kind, PendingRequestKind::UserInput { .. }));
        let (response, outcome) = build_server_response(
            &pending,
            &params,
            PendingResponse::UserInput {
                answers: vec![crate::core::model::QuestionAnswer {
                    question_id: "q1".into(),
                    answers: vec!["dev".into()],
                }],
            },
        )
        .unwrap();
        assert_eq!(outcome, RequestOutcome::Answered);
        assert_eq!(response["answers"]["q1"]["answers"][0], "dev");
    }

    #[test]
    fn preserves_codex_available_decisions_exactly() {
        let params = json!({
            "threadId": "thread-1",
            "turnId": "turn-1",
            "itemId": "item-1",
            "command": "cargo test",
            "availableDecisions": [
                "accept",
                {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["cargo", "test"]}},
                "decline"
            ]
        });
        let incoming = map_server_request(
            &RpcId::Number(10),
            "item/commandExecution/requestApproval",
            &params,
        )
        .unwrap();
        let IncomingServerRequest::Supported { pending, .. } = incoming else {
            panic!("expected supported");
        };
        let PendingRequestKind::CommandApproval { decisions, .. } = &pending.kind else {
            panic!("expected command approval");
        };
        assert_eq!(
            decisions
                .iter()
                .map(|choice| choice.kind.as_str())
                .collect::<Vec<_>>(),
            ["accept", "acceptWithExecpolicyAmendment", "decline"]
        );
        let (response, outcome) = build_server_response(
            &pending,
            &params,
            PendingResponse::Approval {
                decision: decisions[1].id.clone(),
            },
        )
        .unwrap();
        assert_eq!(outcome, RequestOutcome::AcceptedWithRule);
        assert_eq!(
            response["decision"]["acceptWithExecpolicyAmendment"]["execpolicy_amendment"][1],
            "test"
        );
        assert!(
            build_server_response(
                &pending,
                &params,
                PendingResponse::Approval {
                    decision: "invented".into(),
                },
            )
            .is_err()
        );
    }

    #[test]
    fn maps_permissions_and_elicitation_responses() {
        let params = json!({
            "threadId": "thread-1",
            "turnId": "turn-1",
            "itemId": "item-1",
            "cwd": "/tmp/project",
            "permissions": {"network": {"hosts": ["example.com"]}}
        });
        let incoming = map_server_request(
            &RpcId::Number(11),
            "item/permissions/requestApproval",
            &params,
        )
        .unwrap();
        let IncomingServerRequest::Supported { pending, .. } = incoming else {
            panic!("expected supported");
        };
        let (granted, outcome) = build_server_response(
            &pending,
            &params,
            PendingResponse::Permissions {
                decision: "acceptForSession".into(),
                scope: None,
            },
        )
        .unwrap();
        assert_eq!(outcome, RequestOutcome::AcceptedForSession);
        assert_eq!(granted["scope"], "session");
        assert_eq!(granted["permissions"]["network"]["hosts"][0], "example.com");

        let (denied, outcome) = build_server_response(
            &pending,
            &params,
            PendingResponse::Permissions {
                decision: "decline".into(),
                scope: None,
            },
        )
        .unwrap();
        assert_eq!(outcome, RequestOutcome::Declined);
        assert_eq!(denied["permissions"], json!({}));

        let elicitation = map_server_request(
            &RpcId::Number(12),
            "mcpServer/elicitation/request",
            &json!({
                "threadId": "thread-1",
                "serverName": "demo",
                "mode": "url",
                "message": "Open the browser",
                "url": "https://example.com",
                "elicitationId": "el-1"
            }),
        )
        .unwrap();
        let IncomingServerRequest::Supported { pending, .. } = elicitation else {
            panic!("expected supported");
        };
        let (answer, outcome) = build_server_response(
            &pending,
            &json!({}),
            PendingResponse::Elicitation {
                action: "accept".into(),
                content_json: None,
                meta_json: None,
            },
        )
        .unwrap();
        assert_eq!(outcome, RequestOutcome::Accepted);
        assert_eq!(answer["action"], "accept");
    }

    #[test]
    fn maps_structured_plan_updates() {
        let mapped = map_notification(
            "turn/plan/updated",
            &json!({
                "threadId": "thread-1",
                "turnId": "turn-1",
                "explanation": "Plan",
                "plan": [
                    {"step": "Implement", "status": "inProgress"},
                    {"step": "Test", "status": "completed"}
                ]
            }),
        )
        .unwrap();
        let MappedThreadEvent::PlanUpdated { text, .. } = mapped else {
            panic!("expected plan update");
        };
        assert!(text.contains("- [ ] Implement"));
        assert!(text.contains("- [x] Test"));
    }
}
