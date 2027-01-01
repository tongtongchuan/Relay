#!/usr/bin/env python3
"""Scripted Codex app-server process used by Relay integration tests.

The fixture speaks the real newline-delimited JSON-RPC protocol over stdin/stdout and
persists thread state in RELAY_FAKE_STATE_DIR so separate Relay processes observe the
same authoritative history. RELAY_FAKE_SCENARIO controls turn timing and reverse RPCs.
"""

import json
import os
import pathlib
import sys
import time
import uuid

# Windows pipes inherit the local code page. JSON-RPC is UTF-8 in both directions.
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")

MALFORMED_ERRORS = {
    "empty_error": {},
    "missing_code": {"message": "missing code"},
    "missing_message": {"code": -32602},
    "array_error": [-32602, "invalid shape"],
    "bad_code": {"code": "-32602", "message": "bad code"},
    "bad_message": {"code": -32602, "message": None},
}
SCENARIO = os.environ.get("RELAY_FAKE_SCENARIO", "complete")
STATE_DIR = pathlib.Path(os.environ.get("RELAY_FAKE_STATE_DIR", "."))
LOG_PATH = os.environ.get("RELAY_FAKE_LOG")
STATE_DIR.mkdir(parents=True, exist_ok=True)
DEFAULT_SANDBOX = (
    "workspace-write"
    if SCENARIO == "folder_defaults" and pathlib.Path.cwd().name == "project"
    else "read-only"
)


def now_s():
    return int(time.time())


def now_ms():
    return int(time.time() * 1000)


def log_entry(entry):
    if not LOG_PATH:
        return
    with open(LOG_PATH, "a", encoding="utf-8") as handle:
        handle.write(json.dumps(entry, ensure_ascii=False, separators=(",", ":")) + "\n")


def send(message):
    sys.stdout.write(json.dumps(message, ensure_ascii=False, separators=(",", ":")) + "\n")
    sys.stdout.flush()


def respond(request_id, result=None):
    send({"jsonrpc": "2.0", "id": request_id, "result": {} if result is None else result})


def respond_location(request_id, method, result):
    # Vary only this reply. Keep the root echo and persisted thread/read intact.
    if SCENARIO == "missing_effective_cwd":
        del result["cwd"]
    elif SCENARIO in ("wrong_effective_cwd", "historical_thread_cwd"):
        other = next((p for p in result["runtimeWorkspaceRoots"] if p != result["cwd"]), str(STATE_DIR))
        if SCENARIO == "historical_thread_cwd":
            result["thread"]["cwd"] = other
        else:
            result["cwd"] = other
            if method == "thread/resume":
                result["sandbox"] = "workspace-write"
    respond(request_id, result)


def respond_error(request_id, code, message):
    send({"jsonrpc": "2.0", "id": request_id, "error": {"code": code, "message": message}})


def notify(method, params):
    send({"jsonrpc": "2.0", "method": method, "params": params})


def thread_path(thread_id):
    return STATE_DIR / f"{thread_id}.json"


def load_thread(thread_id):
    path = thread_path(thread_id)
    if not path.exists():
        return None
    return json.loads(path.read_text(encoding="utf-8"))


def save_thread(thread):
    thread["updatedAt"] = now_s()
    thread["recencyAt"] = thread["updatedAt"]
    path = thread_path(thread["id"])
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(thread, ensure_ascii=False), encoding="utf-8")
    temporary.replace(path)


def public_thread(thread, include_turns=True):
    result = dict(thread)
    result["turns"] = thread.get("turns", []) if include_turns else []
    return result


def new_thread(cwd, model=None, roots=None):
    thread_id = "thread-" + uuid.uuid4().hex[:10]
    timestamp = now_s()
    cwd = cwd or os.getcwd()
    thread = {
        "id": thread_id,
        "sessionId": thread_id,
        "projectId": None,
        "modelProvider": "openai",
        "source": "appServer",
        "cliVersion": "0.179.0",
        "ephemeral": False,
        "forkedFromId": None,
        "parentThreadId": None,
        "preview": "",
        "cwd": cwd,
        "runtimeWorkspaceRoots": list(roots) if roots is not None else [cwd],
        "model": model or "gpt-5",
        "reasoningEffort": "medium",
        "createdAt": timestamp,
        "updatedAt": timestamp,
        "recencyAt": timestamp,
        "status": {"type": "idle"},
        "name": None,
        "agentNickname": None,
        "agentRole": None,
        "turns": [],
        "archived": False,
        "goal": None,
        "turnCounter": 0,
        "indexed": SCENARIO != "lag_index",
    }
    if SCENARIO == "reject_without_rollout":
        # Codex 0.179.0 only persists the rollout once a turn is accepted.
        (STATE_DIR / ("empty-" + thread_id)).touch()
    else:
        save_thread(thread)
    return thread


def first_user_text(turn):
    for item in turn.get("items", []):
        if item.get("type") != "userMessage":
            continue
        parts = []
        for content in item.get("content", []):
            if content.get("type") == "text":
                parts.append(content.get("text", ""))
        if parts:
            return "\n".join(parts)
    return ""


def make_user_item(turn_id, params):
    return {
        "type": "userMessage",
        "id": f"user-{turn_id}",
        "content": params.get("input", []),
        "clientId": params.get("clientUserMessageId"),
    }


def split_chunks(text, size=12):
    return [text[index : index + size] for index in range(0, len(text), size)]


def emit_assistant_stream(thread_id, turn_id, text):
    item_id = f"assistant-{turn_id}"
    notify(
        "item/started",
        {
            "threadId": thread_id,
            "turnId": turn_id,
            "startedAtMs": now_ms(),
            "item": {"type": "agentMessage", "id": item_id, "text": ""},
        },
    )
    for chunk in split_chunks(text):
        notify(
            "item/agentMessage/delta",
            {
                "threadId": thread_id,
                "turnId": turn_id,
                "itemId": item_id,
                "delta": chunk,
            },
        )
    notify(
        "item/completed",
        {
            "threadId": thread_id,
            "turnId": turn_id,
            "completedAtMs": now_ms(),
            "item": {"type": "agentMessage", "id": item_id, "text": text},
        },
    )
    return {"type": "agentMessage", "id": item_id, "text": text, "phase": None}


def complete_turn(thread, turn, status="completed", assistant_text=None, error=None):
    turn["status"] = status
    turn["completedAt"] = now_s()
    thread["indexed"] = True
    if error:
        turn["error"] = {"message": error}
    if assistant_text is not None:
        emit_assistant_stream(thread["id"], turn["id"], assistant_text)
        turn.setdefault("items", []).append(
            {
                "type": "agentMessage",
                "id": f"assistant-{turn['id']}",
                "text": assistant_text,
                "phase": None,
            }
        )
    thread["status"] = {"type": "idle"}
    if not thread.get("preview"):
        thread["preview"] = first_user_text(turn)
    save_thread(thread)
    notify("turn/completed", {"threadId": thread["id"], "turn": turn})
    if (STATE_DIR / "complete-goal").exists():
        thread["goal"]["status"] = "complete"
        save_thread(thread)
        goal = {"threadId": thread["id"], "turnId": turn["id"], "goal": thread["goal"]}
        notify("thread/goal/updated", goal)


active = None


def get_active():
    return active


def set_active(thread_id, turn_id):
    global active
    active = {"threadId": thread_id, "turnId": turn_id}


def clear_active():
    global active
    active = None


def finish_active(status="completed", assistant_text=None, error=None):
    current = get_active()
    if not current:
        return
    thread = load_thread(current["threadId"])
    if not thread:
        clear_active()
        return
    turn = next((t for t in thread.get("turns", []) if t["id"] == current["turnId"]), None)
    if turn is not None:
        complete_turn(thread, turn, status=status, assistant_text=assistant_text, error=error)
    clear_active()


def report_usage(thread_id, turn_id, last, total, capacity=10000):
    notify("thread/tokenUsage/updated", {
        "threadId": thread_id,
        "turnId": turn_id,
        "tokenUsage": {"last": {"totalTokens": last}, "total": {"totalTokens": total},
                       "modelContextWindow": capacity},
    })


def handle_turn_start(request_id, params):
    if SCENARIO == "reject_without_rollout":
        respond_error(request_id, -32602, "first turn rejected")
        return
    thread = load_thread(params["threadId"])
    if thread is None:
        respond_error(request_id, -32004, "thread not found")
        return
    if thread.get("archived"):
        respond_error(request_id, -32009, "thread is archived")
        return
    if SCENARIO == "turn_start_error":
        respond_error(request_id, -32602, "simulated turn start failure")
        return
    thread["turnCounter"] = int(thread.get("turnCounter", 0)) + 1
    turn_number = thread["turnCounter"]
    turn_id = f"turn-{turn_number}"
    turn = {
        "id": turn_id,
        "clientTurnId": None,
        "rootTurnId": None,
        "status": "inProgress",
        "items": [make_user_item(turn_id, params)],
        "error": None,
        "startedAt": now_s(),
        "completedAt": None,
        "durationMs": None,
    }
    if SCENARIO == "history_timing":
        turn["startedAt"] = 1700000000
        turn["items"][0]["startedAtMs"] = turn["startedAt"] * 1000 + 123
    thread.setdefault("turns", []).append(turn)
    thread["status"] = {"type": "active", "activeFlags": []}
    if params.get("model"):
        thread["model"] = params["model"]
    if params.get("effort"):
        thread["reasoningEffort"] = params["effort"]
    if params.get("cwd"):
        thread["cwd"] = params["cwd"]
    if params.get("runtimeWorkspaceRoots") is not None:
        thread["runtimeWorkspaceRoots"] = list(params["runtimeWorkspaceRoots"])
    malformed = MALFORMED_ERRORS.get(SCENARIO.removeprefix("turn_"))
    if (SCENARIO == "lost_queue_reply" and turn_number == 2) or (
        (SCENARIO in ("lost_first_reply", "conflicting_turn") or malformed is not None)
        and turn_number == 1
    ):
        # The process accepted and completed the work but its reply never arrived.
        turn["status"] = "completed"
        thread["status"] = {"type": "idle"}
        save_thread(thread)
        if malformed is not None:
            send({"id": request_id, "error": malformed})
            return
        if SCENARIO == "conflicting_turn":
            send({"id": request_id, "error": {"code": -32602, "message": "conflict"}, "result": {"turn": turn}})
            return
        sys.exit(7)
    save_thread(thread)
    set_active(thread["id"], turn_id)
    if SCENARIO == "pending_first_ack":
        (STATE_DIR / "active-before-ack").touch()
        deadline = time.monotonic() + 10
        while not (STATE_DIR / "release-ack").exists() and time.monotonic() < deadline:
            time.sleep(0.01)

    if SCENARIO in ("history_unloaded_input", "history_orphan"):
        ref = {"threadId": thread["id"], "turnId": turn_id}
        unloaded = SCENARIO == "history_unloaded_input"
        shown = dict(turn, itemsView="notLoaded", items=[]) if unloaded else turn
        respond(request_id, {"turn": shown})
        notify("turn/started", {"threadId": thread["id"], "turn": shown})
        if not unloaded:
            notify("item/agentMessage/delta", {**ref, "itemId": "missing", "delta": "lost"})
            # A subsequent observable update lets the test wait for the orphan.
            emit_assistant_stream(thread["id"], turn_id, "next")
        deadline = time.monotonic() + 10
        while not (STATE_DIR / "continue").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        if unloaded:
            notify("item/started", {**ref, "item": turn["items"][0]})
            emit_assistant_stream(thread["id"], turn_id, "next")
        else:
            turn["items"].extend([
                {"type": "agentMessage", "id": "missing", "text": "lost"},
                {"type": "agentMessage", "id": "assistant-" + turn_id, "text": "next"},
            ])
            complete_turn(thread, turn)
        return

    respond(request_id, {"turn": turn})
    notify("turn/started", {"threadId": thread["id"], "turn": turn})
    if first_user_text(turn).startswith("$write-docs"):
        report_usage(thread["id"], turn_id, 240, 1240)
        if SCENARIO == "usage_replay":
            report_usage("another-thread", turn_id, 600, 2100)
            report_usage(None, turn_id, 700, 2100)
            report_usage(thread["id"], "turn-1", 800, 2100)
            notify("thread/tokenUsage/updated", {"threadId": thread["id"], "turnId": turn_id,
                   "tokenUsage": {"total": {"totalTokens": 900}}})

    if SCENARIO == "finish_during_refresh":
        for rpc in (910, 911):
            send({"jsonrpc": "2.0", "id": rpc, "method": "item/tool/requestUserInput",
                  "params": {"threadId": thread["id"], "turnId": turn_id,
                             "itemId": f"item-{rpc}", "isBlocking": False,
                             "questions": [{"id": "q", "question": "Which format?"}]}})
        return

    if SCENARIO == "resolved_history" and turn_number == 1:
        ref = {"threadId": thread["id"], "turnId": turn_id}
        notify("turn/diff/updated", {**ref, "diff": "+private-patch"})
        def ask(rpc, method, **details):
            send({"jsonrpc": "2.0", "id": rpc, "method": method,
                  "params": {**ref, "itemId": f"item-{rpc}", **details}})

        ask(910, "item/fileChange/requestApproval", grantRoot="/private-root")
        notify("serverRequest/resolved", {"threadId": thread["id"], "requestId": 910})
        for rpc in (911, 912):
            ask(rpc, "item/commandExecution/requestApproval", command="echo private-command")
        ask(913, "item/permissions/requestApproval", permissions={"private-scope": True})
        ask(914, "mcpServer/elicitation/request", mode="form", serverName="private-server",
            turnId=None, requestedSchema={"token": "private-schema"})
        ask(915, "mcpServer/elicitation/request", mode="url", serverName="private-server",
            url="https://example.org/private-url")
        ask(916, "item/tool/requestUserInput", isBlocking=True,
            questions=[{"id": "q", "question": "private-question", "isSecret": True}])
        return

    if SCENARIO == "timeline_outputs":
        ref = {"threadId": thread["id"], "turnId": turn_id}
        notify("turn/diff/updated", {**ref, "diff": "+intermediate"})
        notify("turn/diff/updated", {**ref, "diff": "+latest"})
        turn["durationMs"] = 154000
        turn["items"].extend([
            {"type": "agentMessage", "id": "progress", "phase": "commentary", "text": "Checking"},
            {"type": "commandExecution", "id": "cmd", "command": "echo", "status": "completed",
             "aggregatedOutput": "🔧E340"},
            {"type": "mcpToolCall", "id": "mcp", "tool": "check", "server": "relay", "status": "completed",
             "arguments": {"body": "forbidden-input"}, "result": {"content": [{"text": "E340"}]}},
            {"type": "mcpToolCall", "id": "error", "tool": "check", "server": "relay", "status": "failed",
             "error": {"message": "E340"}},
            {"type": "dynamicToolCall", "id": "dyn", "tool": "check", "status": "completed",
             "contentItems": [{"text": "E340"}]},
            {"type": "functionCallOutput", "id": "out", "name": "check",
             "output": [{"type": "input_text", "text": "E340"}, {"type": "encrypted_content", "text": "forbidden-output"}]},
            {"type": "collabAgentToolCall", "id": "wait", "tool": "wait", "status": "completed",
             "receiverThreadIds": ["z", "a", "z"], "agentsStates": {"a": {"status": "completed", "message": "OK"}}},
            {"type": "agentMessage", "id": "final", "phase": "final_answer", "text": "Done"},
        ])
        complete_turn(thread, turn)
        return

    if SCENARIO == "history_stream" or (SCENARIO == "history_reopen" and turn_number == 2):
        ref = {"threadId": thread["id"], "turnId": turn_id}
        notify("turn/plan/updated", {**ref, "plan": [{"step": "temporary", "status": "pending"}]})
        notify("item/completed", {**ref, "item": {"type": "plan", "id": "real-plan", "text": "final plan"}})
        notify("turn/plan/updated", {**ref, "plan": [{"step": "late update", "status": "completed"}]})
        notify("item/started", {**ref, "item": {"type": "agentMessage", "id": "stream", "text": ""}})
        notify("item/agentMessage/delta", {**ref, "itemId": "stream", "delta": "first"})
        if SCENARIO == "history_reopen":
            # Storage has an older version of the streamed reply.
            turn["items"].append({"type": "agentMessage", "id": "stream", "text": "fir"})
            save_thread(thread)
            return
        deadline = time.monotonic() + 8
        while not (STATE_DIR / "continue").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        notify("item/agentMessage/delta", {**ref, "itemId": "stream", "delta": " second"})
        turn["items"].append({"type": "agentMessage", "id": "stream", "text": "first second"})
        complete_turn(thread, turn)
        return

    if SCENARIO == "burst_then_exit":
        deadline = time.monotonic() + 4
        while not (STATE_DIR / "exit-now").exists() and time.monotonic() < deadline:
            time.sleep(0.001)
        turn["status"] = "completed"
        thread["status"] = {"type": "idle"}
        turn["items"].append({"type": "agentMessage", "id": "item", "text": "x" * 1_000_000})
        save_thread(thread)
        update = {"threadId": thread["id"], "turnId": turn_id, "itemId": "item", "delta": "x" * 400}
        lines = (json.dumps({"jsonrpc": "2.0", "method": "item/agentMessage/delta", "params": update}) + "\n") * 2500
        lines += json.dumps({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": thread["id"], "turn": turn}}) + "\n"
        sys.stdout.write(lines)
        sys.stdout.flush()
        os._exit(7)

    if SCENARIO == "crash":
        sys.stderr.write("fake app-server crashed during turn\n")
        sys.stderr.flush()
        sys.exit(7)

    if SCENARIO == "duplicate_completion" and turn_number == 2:
        notify("turn/completed", {"threadId": thread["id"], "turn": thread["turns"][0]})
        notify("thread/name/updated", {"threadId": thread["id"], "threadName": "after duplicate"})
        return

    if turn_number == 1 and SCENARIO == "slow_plan":
        deadline = time.monotonic() + 5
        while not (STATE_DIR / "release-turn").exists() and time.monotonic() < deadline:
            time.sleep(0.005)

    if turn_number == 1 and SCENARIO in (
        "hold_first", "steer_complete", "lag_index", "lost_queue_reply", "duplicate_completion",
        "delayed_start", "approval_burst",
    ):
        return
    if (STATE_DIR / "hold").exists():
        return

    if SCENARIO == "approval" and first_user_text(turn) == "stream-burst":
        emit_assistant_stream(thread["id"], turn_id, "x" * 60000)
        notify("thread/name/updated", {"threadId": thread["id"], "threadName": "after stream"})
        return

    if SCENARIO in ("approval", "approval_choices"):
        command_item = {
            "type": "commandExecution",
            "id": f"command-{turn_id}",
            "command": "echo hi",
            "cwd": thread["cwd"],
            "status": "inProgress",
            "commandActions": [],
            "source": "agent",
            "processId": None,
        }
        notify(
            "item/started",
            {
                "threadId": thread["id"],
                "turnId": turn_id,
                "startedAtMs": now_ms(),
                "item": command_item,
            },
        )
        # The reverse request uses a numeric request id. Relay responds with a result
        # envelope; the main loop finishes the turn when it arrives.
        send(
            {
                "jsonrpc": "2.0",
                "id": 900,
                "method": "item/commandExecution/requestApproval",
                "params": {
                    "kind": "command",
                    "threadId": thread["id"],
                    "turnId": turn_id,
                    "itemId": command_item["id"],
                    "command": "echo hi",
                    "cwd": thread["cwd"],
                    "reason": "fixture approval",
                    **({"availableDecisions": [
                        {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["echo", "hi"]}},
                        {"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["echo"]}},
                        "decline",
                    ]} if SCENARIO == "approval_choices" else {}),
                    "startedAtMs": now_ms(),
                },
            }
        )
        if first_user_text(turn) == "exit-during-approval":
            deadline = time.monotonic() + 5
            while not (STATE_DIR / "exit-now").exists() and time.monotonic() < deadline:
                time.sleep(0.001)
            sys.exit(7)
        return

    if SCENARIO in ("question", "optional_question"):
        send(
            {
                "jsonrpc": "2.0",
                "id": 901,
                "method": "item/tool/requestUserInput",
                "params": {
                    "threadId": thread["id"],
                    "turnId": turn_id,
                    "itemId": f"question-{turn_id}",
                    "isBlocking": SCENARIO == "question",
                    "questions": [
                        {
                            "id": "target",
                            "header": "Target",
                            "question": "Which target should I use?",
                            "options": [
                                {"label": "dev", "description": "Development"},
                                {"label": "prod", "description": "Production"},
                            ],
                            "isOther": False,
                            "isSecret": False,
                        }
                    ],
                },
            }
        )
        if SCENARIO == "optional_question":
            thread["status"]["activeFlags"] = ["waitingOnUserInput"]
            save_thread(thread)
            notify("thread/status/changed", {"threadId": thread["id"], "status": thread["status"]})
            notify("thread/name/updated", {"threadId": thread["id"], "threadName": "question sent"})
        return

    if SCENARIO == "notification_turns":
        text = first_user_text(turn)
        if text in ("empty", "failed"):
            complete_turn(thread, turn, status="failed" if text == "failed" else "completed")
            notify("turn/completed", {"threadId": thread["id"], "turn": turn})
            notify("thread/name/updated", {"threadId": thread["id"], "threadName": text})
            return
        if text == "finish goal":
            thread["goal"]["status"] = "complete"
            notify("thread/goal/updated", {
                "threadId": thread["id"], "turnId": turn_id, "goal": thread["goal"],
            })

    if SCENARIO == "file_patch":
        item_id = f"file-{turn_id}"
        started_item = {
            "type": "fileChange",
            "id": item_id,
            "changes": [],
            "status": "inProgress",
        }
        notify(
            "item/started",
            {
                "threadId": thread["id"],
                "turnId": turn_id,
                "startedAtMs": now_ms(),
                "item": started_item,
            },
        )
        changes = [
            {
                "path": "src/main.rs",
                "kind": {"type": "update"},
                "diff": "@@ -1 +1 @@\n-old\n+new",
            }
        ]
        notify(
            "item/fileChange/patchUpdated",
            {
                "threadId": thread["id"],
                "turnId": turn_id,
                "itemId": item_id,
                "changes": changes,
            },
        )
        completed_item = {
            "type": "fileChange",
            "id": item_id,
            "changes": changes,
            "status": "completed",
        }
        turn["items"].append(completed_item)
        save_thread(thread)
        notify(
            "item/completed",
            {
                "threadId": thread["id"],
                "turnId": turn_id,
                "completedAtMs": now_ms(),
                "item": completed_item,
            },
        )
        complete_turn(thread, turn, assistant_text="Patched")
        return

    if SCENARIO == "retry":
        notify(
            "error",
            {
                "threadId": thread["id"],
                "turnId": turn_id,
                "error": {"message": "Reconnecting... 1/5"},
                "willRetry": True,
            },
        )

    text = first_user_text(turn)
    complete_turn(thread, turn, assistant_text=f"Echo: {text}")


def handle_turn_steer(request_id, params):
    current = get_active()
    if not current or current["turnId"] != params.get("expectedTurnId"):
        respond_error(request_id, -32602, "no matching active turn")
        return
    thread = load_thread(current["threadId"])
    turn = next(t for t in thread["turns"] if t["id"] == current["turnId"])
    user_item = make_user_item(f"{turn['id']}-steer-{len(turn['items'])}", params)
    turn["items"].append(user_item)
    save_thread(thread)
    respond(request_id, {"turnId": current["turnId"]})
    if SCENARIO in ("history_lagging_completion", "history_full_completion"):
        if SCENARIO == "history_lagging_completion":
            (STATE_DIR / "delayed-input").write_text(json.dumps(turn["items"].pop()))
        # Stream the reply before the completed turn supplies the item order.
        complete_turn(thread, turn, assistant_text="reply")
        return
    if SCENARIO == "history_timing":
        original = turn["items"][0]
        notify("item/started", {**current, "item": original, "startedAtMs": turn["startedAt"] * 1000 + 456})
        notify("item/completed", {**current, "item": original, "completedAtMs": now_ms()})
        notify("turn/plan/updated", {**current, "plan": [{"step": "temporary", "status": "pending"}]})
    if SCENARIO in ("history_steer", "history_steer_paginated"):
        if len(turn["items"]) == 2:
            return  # The first steer is persisted but has not been delivered to the UI.
        notify("item/completed", {**current, "item": turn["items"][-2]})
        deadline = time.monotonic() + 10
        while not (STATE_DIR / "release-steer").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
    notify(
        "item/completed",
        {
            "threadId": thread["id"],
            "turnId": current["turnId"],
            "completedAtMs": now_ms(),
            "item": user_item,
        },
    )
    if SCENARIO == "steer_complete":
        text = first_user_text(turn)
        finish_active(status="completed", assistant_text=f"Steered: {text}")


def handle_turn_interrupt(request_id, params):
    current = get_active()
    if not current or current["turnId"] != params.get("turnId"):
        respond_error(request_id, -32602, "no matching active turn")
        return
    respond(request_id, {})
    finish_active(status="interrupted")


def handle_thread_list(request_id, params):
    included = params.get("includedThreadIds")
    archived_filter = params.get("archived")
    threads = []
    for path in sorted(STATE_DIR.glob("*.json")):
        try:
            thread = json.loads(path.read_text(encoding="utf-8"))
        except Exception:
            continue
        if included is not None and thread.get("id") not in included:
            continue
        if archived_filter is not None and bool(thread.get("archived")) != bool(archived_filter):
            continue
        if not thread.get("indexed", True):
            continue
        threads.append(public_thread(thread, include_turns=False))
    threads.sort(key=lambda item: item.get("recencyAt") or 0, reverse=True)
    respond(
        request_id,
        {"data": threads, "nextCursor": None, "backwardsCursor": None},
    )


def handle_request(request_id, method, params):
    if method == "skills/list":
        # Simulate an unavailable workspace mount returning during preflight.
        if SCENARIO == "slow_plan" and (STATE_DIR.parent / "unmounted").is_dir():
            (STATE_DIR.parent / "unmounted").rename(STATE_DIR.parent / "extra")
        respond(request_id, {"data": [{"skills": [
            {"name": "write-docs", "enabled": True, "description": "Write docs", "path": "/skills/docs/SKILL.md"},
            {"name": "disabled", "enabled": False, "description": "Unavailable", "path": "/skills/hide/SKILL.md"}
        ]}]})
        return
    if method == "account/rateLimits/read":
        respond(request_id, {"rateLimits": {"primary": {"usedPercent": 71, "resetsAt": 400, "windowDurationMins": 300}}})
        return
    if method == "mcpServerStatus/list":
        if params.get("cursor") == "page-two":
            respond(request_id, {"data": [{"name": "docs", "runtimeStatus": "connected", "tools": {"find": {}}}]})
        else:
            respond(request_id, {"data": [{"name": "app", "toolsError": "not signed in"}], "nextCursor": "page-two"})
        return
    if method in ("thread/start", "turn/start"):
        key = method.split("/")[0]
        malformed = {
            key + "_array_success": {key: ["unconfirmed-id"]},
            key + "_positional_success": [{"id": "unconfirmed-id"}],
            key + "_blank_success": {key: {"id": "  "}},
            key + "_numeric_success": {key: {"id": 1234}},
            key + "_id_only_success": {key: {"id": "unconfirmed-id"}},
            "turn_bad_status_success": {"turn": {"id": "unconfirmed-id", "items": [], "status": "bogus"}},
            "turn_no_status_success": {"turn": {"id": "unconfirmed-id", "items": []}},
            "turn_bad_item_success": {"turn": {"id": "unconfirmed-id", "items": [{}], "status": "inProgress"}},
            "turn_no_items_success": {"turn": {"id": "unconfirmed-id", "status": "inProgress"}},
        }
        if SCENARIO.startswith(key + "_") and SCENARIO in malformed:
            respond(request_id, malformed[SCENARIO])
            return
    if method in ("thread/read", "thread/resume"):
        thread_id = params["threadId"]
        if (STATE_DIR / ("empty-" + thread_id)).exists():
            missing = "no rollout found for thread id " + thread_id
            inconclusive = {
                "unconfirmed_resume": (-32600, "thread not loaded: " + thread_id),
                "wrapped_resume": (-32603, "storage unavailable, cannot confirm: " + missing),
                "internal_resume": (-32603, missing),
                "prefixed_resume": (-32600, "cannot confirm: " + missing),
                "other_resume": (-32600, missing + "-other"),
            }
            if method == "thread/resume" and SCENARIO in inconclusive:
                respond_error(request_id, *inconclusive[SCENARIO])
                return
            reason = "thread not loaded: " if method == "thread/read" else "no rollout found for thread id "
            respond_error(request_id, -32600, reason + thread_id)
            return
    if method == "model/list" and (STATE_DIR / "pause-models").exists():
        (STATE_DIR / "paused").touch()
        deadline = time.monotonic() + 8
        while not (STATE_DIR / "release").exists() and time.monotonic() < deadline:
            time.sleep(0.01)
    if SCENARIO == "paused_cwd" and (
        pathlib.Path.cwd() == (STATE_DIR.parent / "project").resolve() or method == "thread/unarchive"
    ):
        # A pending restore runs in a catalog process before the live resume.
        pause = STATE_DIR / "pause"
        if pause.exists():
            target = pause.read_text()
            if target == method:
                (STATE_DIR / "paused").touch()
                deadline = time.monotonic() + 8
                while not (STATE_DIR / "release").exists() and time.monotonic() < deadline:
                    time.sleep(0.01)

    if method == "initialize":
        if SCENARIO == "initialization_failure":
            sys.exit(7)
        respond(
            request_id,
            {
                "userAgent": "relay-fake/0.178.0" if SCENARIO == "fork_old" else "Codex Desktop/0.179.0 (Linux)",
                "codexHome": str(STATE_DIR),
                "platformFamily": "unix",
                "platformOs": sys.platform,
            },
        )
        return

    if method == "thread/start":
        if SCENARIO == "delayed_start":
            deadline = time.monotonic() + 8
            while not (STATE_DIR / "release-start").exists() and time.monotonic() < deadline:
                time.sleep(0.01)
        if SCENARIO == "reject_start":
            respond_error(request_id, -32602, "rejected start")
            return
        cwd = params.get("cwd") or os.getcwd()
        requested_roots = params.get("runtimeWorkspaceRoots")
        roots = list(requested_roots) if requested_roots is not None else [cwd]
        thread = new_thread(cwd, params.get("model"), roots)
        if SCENARIO in ("history_stream", "history_reopen", "history_steer_paginated", "resolved_history"):
            thread["historyMode"] = "paginated"
            save_thread(thread)
        # Windows locks a process's cwd. Let offline-folder tests move it
        # while the simulated thread keeps its original working directory.
        if (STATE_DIR / "release-cwd").exists():
            os.chdir(STATE_DIR)
        malformed = MALFORMED_ERRORS.get(SCENARIO.removeprefix("start_"))
        if malformed is not None:
            send({"id": request_id, "error": malformed})
            return
        if SCENARIO == "malformed_start":
            send({"id": request_id, "error": None})
            return
        if SCENARIO == "lost_start":
            sys.exit(7)
        sandbox = {
            "workspace-write": "workspaceWrite",
            "danger-full-access": "dangerFullAccess",
            "read-only": "readOnly",
        }[params.get("sandbox", DEFAULT_SANDBOX)]
        result = {
            "thread": public_thread(thread, include_turns=True),
            "model": thread["model"],
            "modelProvider": "openai",
            "reasoningEffort": thread["reasoningEffort"],
            "cwd": thread["cwd"],
            "runtimeWorkspaceRoots": [] if SCENARIO == "drop_runtime_roots" else roots,
            "approvalPolicy": params.get("approvalPolicy", "on-request"),
            "approvalsReviewer": params.get("approvalsReviewer", "user"),
            "sandbox": {"type": sandbox},
        }
        # Only change the start reply's root list. The effective cwd and
        # persisted thread still describe the requested working directory.
        if SCENARIO == "start_extra_root":
            result["runtimeWorkspaceRoots"] = [*roots, str(STATE_DIR)]
        elif SCENARIO == "start_replaced_root":
            result["runtimeWorkspaceRoots"] = [str(STATE_DIR)]
        elif SCENARIO == "start_omitted_roots":
            del result["runtimeWorkspaceRoots"]
        if SCENARIO == "thread_no_model_success":
            del result["model"]
        if SCENARIO == "thread_no_turns_success":
            del result["thread"]["turns"]
        if SCENARIO == "thread_bad_status_success":
            result["thread"]["status"] = {"type": "bogus"}
        respond_location(request_id, method, result)
        return

    if method == "thread/resume":
        if SCENARIO == "slow_open":
            time.sleep(5)
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        if SCENARIO == "archive_on_resume":
            thread["archived"] = True
            save_thread(thread)
        if thread.get("archived"):
            respond_error(request_id, -32009, "thread is archived")
            return
        if params.get("cwd"):
            thread["cwd"] = params["cwd"]
        if params.get("runtimeWorkspaceRoots") is not None:
            thread["runtimeWorkspaceRoots"] = list(params["runtimeWorkspaceRoots"])
        save_thread(thread)
        roots = list(thread.get("runtimeWorkspaceRoots") or [thread["cwd"]])
        respond_location(
            request_id,
            method,
            {
                "thread": public_thread(thread, include_turns=True),
                "model": thread.get("model") or "gpt-5",
                "modelProvider": "openai",
                "reasoningEffort": thread.get("reasoningEffort") or "medium",
                "cwd": thread.get("cwd") or os.getcwd(),
                "runtimeWorkspaceRoots": [] if SCENARIO == "drop_runtime_roots" else roots,
                "approvalPolicy": params.get("approvalPolicy", "on-request"),
                "approvalsReviewer": params.get("approvalsReviewer", "user"),
                "sandbox": params.get("sandbox", DEFAULT_SANDBOX),
                "collaborationMode": None,
            },
        )
        if SCENARIO == "usage_replay" and thread.get("turns"):
            # Codex 0.179 sends this before the first thread/read response.
            # Also exercise a fork that echoes the parent's most recent turn.
            report_usage(thread["id"], thread["turns"][-1]["id"], 46, 92, 9500)
        return

    if method == "thread/read":
        if SCENARIO == "finish_during_refresh" and get_active():
            # These notifications queue behind the refresh operation. The
            # reply already includes the completed turn, but no usage or answers.
            ref = get_active()
            report_usage(ref["threadId"], ref["turnId"], 73, 150)
            notify("serverRequest/resolved", {"threadId": ref["threadId"], "requestId": 910})
            finish_active(assistant_text="Done")
            notify("thread/name/updated", {"threadId": ref["threadId"], "threadName": "refreshed"})
        if (STATE_DIR / "burst").exists() and (STATE_DIR / "fail-recovery").exists():
            (STATE_DIR / "fail-recovery").unlink()
            respond_error(request_id, -32000, "transient history read failure")
            return
        if SCENARIO == "approval_burst" and not (STATE_DIR / "burst").exists():
            # Emit a request between stream updates while Relay awaits this read.
            (STATE_DIR / "burst").touch()
            thread = load_thread(params["threadId"])
            thread["status"] = {"type": "active", "activeFlags": ["waitingOnApproval"]}
            save_thread(thread)
            update = {"threadId": thread["id"], "turnId": "turn-1", "itemId": "output-1", "delta": "x"}
            notify("item/commandExecution/outputDelta", update)
            send({
                "jsonrpc": "2.0",
                "id": 900,
                "method": "item/commandExecution/requestApproval",
                "params": {
                    "threadId": thread["id"],
                    "turnId": "turn-1",
                    "itemId": "command-1",
                    "command": "echo test",
                    "cwd": thread["cwd"],
                },
            })
            for _ in range(4200):
                notify("item/commandExecution/outputDelta", update)
            notify("thread/name/updated", {"threadId": thread["id"], "threadName": "after burst"})
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        if SCENARIO == "resolved_history" and (STATE_DIR / "latest-only").exists():
            thread["turns"] = thread["turns"][-1:]
        respond(
            request_id,
            {"thread": public_thread(thread, include_turns=bool(params.get("includeTurns")))},
        )
        return

    if method in ("thread/turns/list", "thread/items/list"):
        thread = load_thread(params["threadId"])
        if not thread:
            respond_error(request_id, -32004, "thread not found")
            return
        mode = thread.get("historyTest")
        start = int(params.get("cursor", "opaque/0").split("/")[1])
        if method == "thread/items/list":
            if mode == "unsupported":
                respond_error(request_id, -32601, "thread/items/list is not supported yet")
                return
            turn = next(t for t in thread["turns"] if t["id"] == params["turnId"])
            rows = [{"turnId": turn["id"], "item": item, "outputDeferred": mode == "deferred"}
                    for item in turn["items"]]
            if mode == "missing_anchor":
                rows = []
            if mode == "envelope_time":
                rows[-1]["startedAtMs"] = 1700000456000
            limit = 1
        else:
            rows = list(thread["turns"])
            if params["sortDirection"] == "desc":
                rows.reverse()
            view = params.get("itemsView", "summary")
            if view == "full" and mode in ("partial", "deferred", "unsupported", "wrong_anchor", "missing_anchor"):
                view = "summary"
            if view == "full" and mode in ("empty_notloaded", "empty_continuation", "envelope_time"):
                view = "notLoaded"
            if view == "summary":
                rows = [dict(t, itemsView=view, items=[{
                    "id": t["items"][1]["id"],
                    "type": "plan" if mode == "wrong_anchor" else "agentMessage",
                    "text": "short",
                }]) for t in rows]
            elif view == "notLoaded":
                rows = [dict(t, itemsView=view, items=[]) for t in rows]
                if params["sortDirection"] == "asc":
                    if mode == "wrong_probe":
                        rows[0]["id"] = "different-first-turn"
                    elif mode == "empty_probe":
                        rows = []
            else:
                rows = [dict(t, itemsView=view) for t in rows]
            limit = params["limit"]
        end = start + limit
        data = rows[start:end]
        cursor = f"opaque/{end}" if end < len(rows) else None
        if method == "thread/items/list" and mode == "empty_continuation" and start:
            data = []
            cursor = None
        if start and mode == "failure":
            respond_error(request_id, -32000, "failed to read next page")
            return
        if start and mode == "empty":
            data = []
        if start and mode == "cycle":
            cursor = params["cursor"]
        if start and mode == "missing":
            data = data[1:]
        if start and mode == "shrinking":
            data.insert(0, dict(rows[start - 1], items=[]))
        if mode == "slow":
            time.sleep(5)
        page = {"data": data, "nextCursor": cursor}
        if thread.get("historyMode") == "paginated" and params.get("itemsView") == "notLoaded":
            page["itemsRevision"] = "v2" if mode == "changed" and params["sortDirection"] == "desc" else "v1"
        respond(request_id, page)
        return

    if method == "thread/list":
        if SCENARIO == "paused_lookup":
            deadline = time.monotonic() + 8
            while not (STATE_DIR / "release-lookup").exists() and time.monotonic() < deadline:
                time.sleep(0.01)
        handle_thread_list(request_id, params)
        return

    if method == "thread/archive":
        if SCENARIO == "paused_archive_retry":
            if not (STATE_DIR / "failed-once").exists():
                (STATE_DIR / "failed-once").touch()
                respond_error(request_id, -32000, "archive unavailable")
                return
            (STATE_DIR / "retry-started").touch()
            deadline = time.monotonic() + 5
            while not (STATE_DIR / "allow-retry").exists() and time.monotonic() < deadline:
                time.sleep(0.01)
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        thread["archived"] = True
        save_thread(thread)
        respond(request_id, {})
        return

    if method == "thread/unarchive":
        if (STATE_DIR / "pause-restore").exists():
            (STATE_DIR / "restore-started").touch()
            deadline = time.monotonic() + 8
            while not (STATE_DIR / "release-restore").exists() and time.monotonic() < deadline:
                time.sleep(0.01)
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        thread["archived"] = False
        save_thread(thread)
        respond(request_id, {})
        return

    if method == "thread/delete":
        path = thread_path(params.get("threadId", ""))
        if path.exists():
            path.unlink()
            respond(request_id, {})
        else:
            respond_error(request_id, -32004, "thread not found")
        return

    if method == "thread/name/set":
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        if SCENARIO == "archive_events":
            thread["archived"] = params.get("name") == "archive"
            method = "thread/archived" if thread["archived"] else "thread/unarchived"
            notify(method, {"threadId": thread["id"]})
        thread["name"] = params.get("name")
        save_thread(thread)
        if SCENARIO == "archive_events" and (STATE_DIR / "hold-rename").exists():
            # thread/archived is already on the wire. Runtime holds op until the reply.
            (STATE_DIR / "archive-sent").touch()
            deadline = time.monotonic() + 6
            while not (STATE_DIR / "release-rename").exists() and time.monotonic() < deadline:
                time.sleep(0.01)
        respond(request_id, {})
        notify(
            "thread/name/updated",
            {"threadId": thread["id"], "threadName": params.get("name")},
        )
        return

    if method == "thread/fork":
        if SCENARIO == "fork_invalid_params":
            respond_error(request_id, -32602, "unsupported fork field")
            return
        source = load_thread(params.get("threadId"))
        if source is None:
            respond_error(request_id, -32004, "thread not found")
            return
        turns = source.get("turns", [])
        if "beforeTurnId" in params and "lastTurnId" in params:
            respond_error(request_id, -32602, "conflicting fork boundaries")
            return
        boundary = params.get("beforeTurnId") or params.get("lastTurnId")
        if boundary and SCENARIO != "fork_ignores_boundary":
            index = next((i for i, turn in enumerate(turns) if turn["id"] == boundary), None)
            if index is None or turns[index]["status"] == "inProgress":
                respond_error(request_id, -32602, "invalid fork boundary")
                return
            turns = turns[:index + int("lastTurnId" in params)]
        cwd = params.get("cwd") or source.get("cwd") or os.getcwd()
        requested_roots = params.get("runtimeWorkspaceRoots")
        roots = list(requested_roots) if requested_roots is not None else [cwd]
        forked = new_thread(cwd, source.get("model"), roots)
        forked["forkedFromId"] = source["id"]
        forked["preview"] = first_user_text(turns[0]) if turns else ""
        forked["turns"] = json.loads(json.dumps(turns))
        forked["turnCounter"] = len(turns)
        if source.get("goal"):
            forked["goal"] = dict(source["goal"], threadId=forked["id"])
            if not params.get("deferGoalContinuation"):
                forked["status"] = {"type": "active", "activeFlags": []}
        if SCENARIO == "fork_extra_item" and turns:
            forked["turns"][-1]["items"].append({"type": "agentMessage", "id": "later", "text": "unexpected"})
        if SCENARIO == "fork_changed_output":
            forked["turns"][0]["items"][1]["output"] = "after"
        if SCENARIO == "fork_agent_order":
            item = forked["turns"][0]["items"][1]
            item["agentsStates"] = dict(reversed(list(item["agentsStates"].items())))
        save_thread(forked)
        if SCENARIO in ("fork_internal_error", "fork_delayed_reply"):
            (STATE_DIR / "child-created").touch()
            if SCENARIO == "fork_internal_error":
                respond_error(request_id, -32603, "Internal error")
                return
            time.sleep(1)
        if SCENARIO == "fork_lost_reply":
            sys.exit(7)
        respond_location(
            request_id,
            method,
            {
                "thread": public_thread(forked, include_turns=True),
                "model": forked["model"],
                "modelProvider": "openai",
                "reasoningEffort": forked["reasoningEffort"],
                "cwd": forked["cwd"],
                "runtimeWorkspaceRoots": [] if SCENARIO == "drop_runtime_roots" else roots,
                "approvalPolicy": "on-request",
                "approvalsReviewer": "user",
                "sandbox": "read-only",
            },
        )
        return

    if method == "thread/settings/update":
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        if params.get("effort") == "unsupported":
            respond_error(request_id, -32602, "unsupported reasoning effort")
            return
        thread["reasoningEffort"] = params["effort"]
        save_thread(thread)
        respond(request_id, {})
        return

    if method in ("thread/goal/set", "thread/goal/clear") and (STATE_DIR / "reject-goal").exists():
        respond_error(request_id, -32602, "simulated goal change failure")
        return

    if method == "thread/goal/get":
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        if SCENARIO == "refresh_goal_metadata" and thread.get("goal"):
            thread["goal"]["updatedAt"] += 1
            save_thread(thread)
        respond(request_id, {"goal": thread.get("goal")})
        return

    if method == "thread/goal/set":
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        timestamp = now_ms()
        existing = thread.get("goal")
        goal = {
            "threadId": thread["id"],
            "objective": params.get("objective") or (existing or {}).get("objective", ""),
            "status": params.get("status") or (existing or {}).get("status", "active"),
            "tokenBudget": params.get("tokenBudget"),
            "tokensUsed": (existing or {}).get("tokensUsed", 0),
            "timeUsedSeconds": (existing or {}).get("timeUsedSeconds", 0),
            "createdAt": (existing or {}).get("createdAt", timestamp),
            "updatedAt": timestamp,
        }
        thread["goal"] = goal
        save_thread(thread)
        respond(request_id, {"goal": goal})
        notify(
            "thread/goal/updated",
            {"threadId": thread["id"], "turnId": None, "goal": goal},
        )
        if SCENARIO == "automatic_goal_pause":
            if goal["status"] == "active":
                turn = {"id": "auto", "items": [], "status": "inProgress", "startedAt": now_s()}
                thread["turns"].append(turn)
                thread["status"] = {"type": "active", "activeFlags": []}
                save_thread(thread)
                notify("turn/started", {"threadId": thread["id"], "turn": turn})
            elif goal["status"] == "paused":
                complete_turn(thread, thread["turns"][-1], assistant_text="intermediate")
        return

    if method == "thread/goal/clear":
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        thread["goal"] = None
        save_thread(thread)
        respond(request_id, {"cleared": True})
        notify("thread/goal/cleared", {"threadId": thread["id"]})
        return

    if method == "thread/compact/start":
        thread = load_thread(params.get("threadId"))
        if thread is None:
            respond_error(request_id, -32004, "thread not found")
            return
        turn_id = f"compact-{len(thread.get('turns', [])) + 1}"
        item = {"type": "contextCompaction", "id": f"compact-item-{turn_id}"}
        turn = {
            "id": turn_id,
            "clientTurnId": None,
            "rootTurnId": None,
            "status": "completed",
            "items": [item],
            "error": None,
            "startedAt": now_s(),
            "completedAt": now_s(),
            "durationMs": 0,
        }
        thread.setdefault("turns", []).append(turn)
        save_thread(thread)
        respond(request_id, {})
        if SCENARIO == "usage_compact":
            started = {**turn, "status": "inProgress", "items": [], "completedAt": None}
            notify("turn/started", {"threadId": thread["id"], "turn": started})
            notify("item/started", {"threadId": thread["id"], "turnId": turn_id,
                                    "startedAtMs": now_ms(), "item": item})
            for used, total in [(46, 92), (46, 138), (6205, 138)]:
                report_usage(thread["id"], turn_id, used, total, 9500)
        if SCENARIO == "paused_compact_start":
            # The start response may arrive before the first turn notification.
            deadline = time.monotonic() + 5
            while not (STATE_DIR / "release-compact").exists() and time.monotonic() < deadline:
                time.sleep(0.01)
        if (STATE_DIR / "hold").exists():
            started = {**turn, "status": "inProgress", "items": [], "completedAt": None}
            notify("turn/started", {"threadId": thread["id"], "turn": started})
            deadline = time.monotonic() + 5
            while (STATE_DIR / "hold").exists() and time.monotonic() < deadline:
                time.sleep(0.005)
            if (STATE_DIR / "lose-completion").exists():
                return
        notify(
            "item/completed",
            {
                "threadId": thread["id"],
                "turnId": turn_id,
                "completedAtMs": now_ms(),
                "item": item,
            },
        )
        notify("thread/compacted", {"threadId": thread["id"], "turnId": turn_id})
        notify("turn/completed", {"threadId": thread["id"], "turn": turn})
        return

    if method == "turn/start":
        handle_turn_start(request_id, params)
        return

    if method == "turn/steer":
        handle_turn_steer(request_id, params)
        return

    if method == "turn/interrupt":
        handle_turn_interrupt(request_id, params)
        return

    if method == "config/read":
        if (STATE_DIR / "no-config").exists():
            respond_error(request_id, -32603, "simulated config read failure")
            return
        if params.get("cwd") != os.getcwd() or params.get("includeLayers") is not False:
            respond_error(request_id, -32602, "Expected project cwd without layers")
            return
        if SCENARIO == "folder_defaults":
            primary = pathlib.Path(params["cwd"]).name == "project"
            respond(request_id, {"config": {
                "model": "gpt-5" if primary else "gpt-5-mini",
                "model_reasoning_effort": "medium" if primary else "xhigh",
                "sandbox_mode": DEFAULT_SANDBOX,
                "approval_policy": "on-request",
            }})
            return
        respond(request_id, {"config": {
            "model": "gpt-5-mini",
            "model_reasoning_effort": "xhigh",
            "sandbox_mode": "workspace-write",
            "approval_policy": "on-request",
            "approvals_reviewer": "auto_review",
            "unrelated": "not part of the response to the UI",
        }})
        return

    if method == "model/list":
        if (STATE_DIR / "no-models").exists():
            respond_error(request_id, -32603, "simulated model list failure")
            return
        respond(
            request_id,
            {
                "data": [
                    {
                        "id": "gpt-5",
                        "model": "gpt-5",
                        "displayName": "GPT-5",
                        "description": "Fixture default model",
                        "defaultReasoningEffort": "medium",
                        "supportedReasoningEfforts": [
                            {"reasoningEffort": "low", "description": "Fast"},
                            {"reasoningEffort": "medium", "description": "Balanced"},
                            {"reasoningEffort": "high", "description": "Deep"},
                        ],
                        "isDefault": True,
                        "hidden": False,
                    },
                    {
                        "id": "gpt-5-mini",
                        "model": "gpt-5-mini",
                        "displayName": "GPT-5 mini",
                        "description": "Fixture compact model",
                        "inputModalities": ["text"],
                        "defaultReasoningEffort": "low",
                        "supportedReasoningEfforts": [
                            {"reasoningEffort": "low", "description": "Fast"}
                        ],
                        "isDefault": False,
                        "hidden": False,
                    },
                ],
                "nextCursor": None,
            },
        )
        return

    if method == "collaborationMode/list":
        if SCENARIO == "slow_plan":
            deadline = time.monotonic() + 5
            while not (STATE_DIR / "release-plan").exists() and time.monotonic() < deadline:
                time.sleep(0.005)
        modes = (
            []
            if SCENARIO == "no_plan"
            else [
                {"name": "Plan", "mode": "plan", "model": None, "reasoning_effort": None},
                {"name": "Default", "mode": "default", "model": None, "reasoning_effort": None},
            ]
        )
        respond(request_id, {"data": modes})
        return

    if method == "fuzzyFileSearch":
        files = []
        query = (params.get("query") or "").casefold()
        for root in params.get("roots") or [os.getcwd()]:
            base = pathlib.Path(root)
            if not base.is_dir():
                continue
            entries = []
            for path in base.rglob("*"):
                try:
                    relative = path.relative_to(base).as_posix()
                except ValueError:
                    continue
                if len(relative.split("/")) > 8:
                    continue
                if query and query not in relative.casefold() and query not in path.name.casefold():
                    continue
                entries.append(path)
            for path in sorted(entries, key=lambda item: item.as_posix().casefold()):
                relative = path.relative_to(base).as_posix()
                files.append(
                    {
                        "file_name": path.name,
                        "path": relative,
                        "root": root,
                        "match_type": "directory" if path.is_dir() else "file",
                        "score": 100,
                        "indices": None,
                    }
                )
        respond(request_id, {"files": files})
        return

    respond_error(request_id, -32601, f"unknown method {method}")


def handle_client_response(message):
    request_id = message.get("id")
    if SCENARIO == "resolved_history":
        notify("serverRequest/resolved", {"threadId": get_active()["threadId"], "requestId": request_id})
        if request_id == 916:
            finish_active(assistant_text="Done")
        return
    if request_id == 900 and SCENARIO in ("approval", "approval_choices", "approval_burst"):
        current = get_active()
        if not current:
            return
        thread = load_thread(current["threadId"])
        turn = next(t for t in thread["turns"] if t["id"] == current["turnId"])
        command_id = f"command-{current['turnId']}"
        command_item = {
            "type": "commandExecution",
            "id": command_id,
            "command": "echo hi",
            "cwd": thread["cwd"],
            "status": "completed",
            "aggregatedOutput": "hi\n",
            "exitCode": 0,
            "durationMs": 10,
            "commandActions": [],
            "source": "agent",
            "processId": None,
        }
        turn["items"].append(command_item)
        save_thread(thread)
        notify(
            "item/completed",
            {
                "threadId": thread["id"],
                "turnId": current["turnId"],
                "completedAtMs": now_ms(),
                "item": command_item,
            },
        )
        decision = (message.get("result") or {}).get("decision")
        finish_active(
            status="completed",
            assistant_text=f"Approval response: {decision}",
        )
    elif request_id == 901 and SCENARIO == "question":
        answers = (message.get("result") or {}).get("answers") or {}
        answer = ""
        if "target" in answers:
            answer = (answers["target"].get("answers") or [""])[0]
        finish_active(status="completed", assistant_text=f"Target: {answer}")


def main():
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            message = json.loads(line)
        except Exception:
            continue
        log_entry({"pid": os.getpid(), "message": message})
        if "method" in message:
            request_id = message.get("id")
            method = message["method"]
            params = message.get("params") or {}
            if request_id is None:
                continue
            handle_request(request_id, method, params)
        elif "id" in message:
            handle_client_response(message)


if __name__ == "__main__":
    main()
