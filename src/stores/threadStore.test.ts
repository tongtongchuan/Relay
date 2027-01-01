import { beforeEach, describe, expect, it } from "vitest";

import type { PendingRequest, ThreadEvent, ThreadLifecycleStatus, TimelineItem } from "../lib/ipc";
import { makeSnapshot } from "../test/mockIpc";
import {
  createThreadReplica,
  isThreadBusy,
  reduceThreadEvent,
  useThreadStore,
} from "./threadStore";

const assistantItem: TimelineItem = {
  id: "item-1",
  turnId: "turn-1",
  createdAt: 1000,
  kind: { type: "assistantMessage", text: "Hel" },
};

describe("thread event reducer", () => {
  it("keeps a fork editable until the inherited Goal starts advancing", () => {
    const goal = {
      threadId: "thread-1", objective: "Finish later", status: "active", tokenBudget: null,
      tokensUsed: 0, timeUsedSeconds: 0, createdAt: 1, updatedAt: 1,
    };
    const fork = makeSnapshot({ goal, goalContinuationDeferred: true });
    expect(isThreadBusy(fork)).toBe(false);
    expect(isThreadBusy({ ...fork, status: "running" })).toBe(true);
    const refresh = reduceThreadEvent(createThreadReplica(fork), fork.seq + 1, {
      type: "goalChanged", goal: { ...goal, updatedAt: 2 }, goalContinuationDeferred: true,
    });
    expect(isThreadBusy(refresh.replica.snapshot)).toBe(false);
    const update = reduceThreadEvent(refresh.replica, fork.seq + 2, { type: "goalChanged", goal });
    expect(isThreadBusy(update.replica.snapshot)).toBe(true);
    expect(isThreadBusy(makeSnapshot({ goal }))).toBe(true);
  });

  it("drops duplicate sequence numbers and keeps the replica unchanged", () => {
    const replica = createThreadReplica(makeSnapshot({ seq: 5 }));
    const result = reduceThreadEvent(replica, 5, {
      type: "timelineItemUpsert",
      item: assistantItem,
    });
    expect(result.outcome).toBe("duplicate");
    expect(result.replica).toBe(replica);
  });

  it("flags gaps without applying out-of-order events", () => {
    const replica = createThreadReplica(makeSnapshot({ seq: 5 }));
    const result = reduceThreadEvent(replica, 8, {
      type: "timelineItemUpsert",
      item: assistantItem,
    });
    expect(result.outcome).toBe("gap");
    expect(result.replica.needsResync).toBe(true);
    expect(result.replica.snapshot.items).toHaveLength(0);
  });

  it("drops a notice about a retry once the connection is back or the turn has ended", () => {
    const after = (willRetry: boolean, event: ThreadEvent) => {
      const message = "Codex says something";
      const replica = createThreadReplica(makeSnapshot({ seq: 1, status: "running", items: [assistantItem] }));
      const noticed = reduceThreadEvent(replica, 2, { type: "notice", message, willRetry }).replica;
      expect(noticed.notice).toEqual({ message, willRetry });
      return reduceThreadEvent(noticed, 3, event).replica.notice;
    };
    const status = (value: ThreadLifecycleStatus): ThreadEvent =>
      ({ type: "statusChanged", status: value, activeTurnId: null, error: null });
    expect(after(true, { type: "timelineItemDelta", itemId: "item-1", delta: "lo" })).toBeNull();
    expect(after(true, { type: "timelineItemUpsert", item: assistantItem })).toBeNull();
    for (const ended of ["idle", "interrupted", "error"] as const) {
      expect(after(true, status(ended))).toBeNull();
      expect(after(false, status(ended))).not.toBeNull();
    }
    for (const active of ["starting", "waitingApproval", "waitingInput"] as const) {
      expect(after(true, status(active))).not.toBeNull();
    }
    expect(after(true, { type: "titleChanged", title: "New" })).not.toBeNull();
  });

  it("reduces timeline upserts, deltas, status, approvals, options, title, queue and goal", () => {
    let replica = createThreadReplica(makeSnapshot({ seq: 0 }));
    const events: ThreadEvent[] = [
      { type: "timelineItemUpsert", item: assistantItem },
      { type: "timelineItemDelta", itemId: "item-1", delta: "lo world" },
      { type: "timelineItemUpsert", item: { ...assistantItem, kind: { type: "assistantMessage", text: "Hello world" } } },
      { type: "statusChanged", status: "waitingApproval", activeTurnId: "turn-1", error: null },
      {
        type: "pendingRequestsChanged",
        pendingRequests: [
          {
            requestId: "req-1",
            createdAt: 10,
            kind: {
              type: "commandApproval",
              itemId: "item-1",
              turnId: "turn-1",
              command: "cargo test",
              cwd: null,
              reason: null,
              decisions: ["accept", "decline"].map((kind) => ({ id: kind, kind, description: null })),
            },
          } satisfies PendingRequest,
        ],
      },
      {
        type: "optionsChanged",
        options: { model: "gpt-5.2", thinking: "high", approvalPreset: "workspaceWrite", planMode: true },
        effectiveModel: "gpt-5.2",
        effectiveReasoningEffort: "high",
      },
      { type: "titleChanged", title: "New title" },
      {
        type: "queueChanged",
        items: [
          { id: 1, threadId: "thread-1", text: "later", attachments: [], createdAt: 20, orderIndex: 1, deliveryUncertain: false },
        ],
      },
      {
        type: "goalChanged",
        goal: {
          threadId: "thread-1",
          objective: "Ship it",
          status: "active",
          tokenBudget: null,
          tokensUsed: 10,
          timeUsedSeconds: 5,
          createdAt: 1,
          updatedAt: 2,
        },
      },
    ];

    events.forEach((event, index) => {
      const result = reduceThreadEvent(replica, index + 1, event);
      expect(result.outcome).toBe("applied");
      replica = result.replica;
    });

    expect(replica.expectedSeq).toBe(events.length + 1);
    expect(replica.snapshot.items[0].kind).toEqual({ type: "assistantMessage", text: "Hello world" });
    expect(replica.snapshot.status).toBe("waitingApproval");
    expect(replica.snapshot.pendingRequests[0].requestId).toBe("req-1");
    expect(replica.snapshot.options.planMode).toBe(true);
    expect(replica.snapshot.title).toBe("New title");
    expect(replica.snapshot.queue[0].text).toBe("later");
    expect(replica.snapshot.goal?.objective).toBe("Ship it");
    expect(replica.snapshot.seq).toBe(events.length);
  });

  it("restores crash details from recovery when the status event is skipped", () => {
    const replica = createThreadReplica(makeSnapshot({ seq: 1, status: "waitingApproval" }));
    const lastError = "Codex app-server exited unexpectedly";
    const recovered = reduceThreadEvent(replica, 5, {
      type: "snapshot",
      snapshot: makeSnapshot({ seq: 5, status: "error", lastError }),
    });
    expect(recovered.replica.lastError).toBe(lastError);
    const refreshed = reduceThreadEvent(recovered.replica, 6, {
      type: "statusChanged", status: "idle", activeTurnId: null, error: null,
    });
    expect(refreshed.replica.lastError).toBeNull();
    expect(refreshed.replica.snapshot.lastError).toBeNull();
  });

  it("replaces a replica from a snapshot event and clears errors", () => {
    const replica = { ...createThreadReplica(makeSnapshot({ seq: 1 })), lastError: "boom" };
    const result = reduceThreadEvent(replica, 2, {
      type: "snapshot",
      snapshot: makeSnapshot({ seq: 2, title: "Resynced", status: "idle" }),
    });
    expect(result.outcome).toBe("applied");
    expect(result.replica.snapshot.title).toBe("Resynced");
    expect(result.replica.expectedSeq).toBe(3);
    expect(result.replica.lastError).toBeNull();
  });

  it("applies an authoritative snapshot even when its sequence is ahead", () => {
    const replica = createThreadReplica(makeSnapshot({ seq: 5, title: "Old" }));
    const result = reduceThreadEvent(replica, 9, {
      type: "snapshot",
      snapshot: makeSnapshot({ seq: 9, title: "Recovered", status: "idle" }),
    });
    expect(result.outcome).toBe("applied");
    expect(result.replica.snapshot.title).toBe("Recovered");
    expect(result.replica.snapshot.seq).toBe(9);
    expect(result.replica.expectedSeq).toBe(10);
    expect(result.replica.needsResync).toBe(false);
  });

  it("still ignores a snapshot older than the current replica", () => {
    const replica = createThreadReplica(makeSnapshot({ seq: 5, title: "Current" }));
    const result = reduceThreadEvent(replica, 4, {
      type: "snapshot",
      snapshot: makeSnapshot({ seq: 4, title: "Stale" }),
    });
    expect(result.outcome).toBe("duplicate");
    expect(result.replica).toBe(replica);
  });
});

describe("thread store", () => {
  beforeEach(() => useThreadStore.getState().reset());

  it("applies intervening timeline updates without rolling back confirmed options", () => {
    const store = useThreadStore.getState();
    const snapshot = makeSnapshot({ seq: 1 });
    snapshot.options.approvalPreset = "workspaceWrite";
    const { threadId } = snapshot;
    store.upsertSnapshot(snapshot);
    const options = { ...snapshot.options, approvalPreset: "readOnly" as const };
    store.confirmOptions(threadId, { options, seq: 6 });
    store.confirmOptions(threadId, { options: snapshot.options, seq: 4 });
    expect(store.applyEvent(threadId, 2, { type: "titleChanged", title: "Renamed" })).toBe("applied");
    store.upsertSnapshot({ ...snapshot, items: [assistantItem], seq: 3 });
    store.applyEvent(threadId, 4, {
      type: "optionsChanged", options: snapshot.options, effectiveModel: "old", effectiveReasoningEffort: null,
    });
    store.applyEvent(threadId, 5, { type: "timelineItemDelta", itemId: assistantItem.id, delta: "lo" });
    expect(useThreadStore.getState().threads[threadId]).toMatchObject({
      expectedSeq: 6, snapshot: { seq: 5, options, items: [{ kind: { text: "Hello" } }] },
    });
    store.applyEvent(threadId, 6, {
      type: "optionsChanged", options, effectiveModel: "current", effectiveReasoningEffort: null,
    });
    expect(useThreadStore.getState().threads[threadId]).toMatchObject({
      expectedSeq: 7, snapshot: { seq: 6, options, effectiveModel: "current" },
    });
  });

  it("creates a replica from a snapshot event for a previously unseen thread", () => {
    const store = useThreadStore.getState();
    const outcome = store.applyEvent("thread-9", 4, {
      type: "snapshot",
      snapshot: makeSnapshot({ threadId: "thread-9", seq: 4 }),
    });
    expect(outcome).toBe("applied");
    expect(useThreadStore.getState().threads["thread-9"].expectedSeq).toBe(5);
  });

  it("updates options, goal and title from sequenced events", () => {
    const store = useThreadStore.getState();
    store.upsertSnapshot(makeSnapshot({ seq: 1 }));
    store.applyEvent("thread-1", 2, {
      type: "optionsChanged",
      options: {
        model: "gpt-5.2",
        thinking: "high",
        approvalPreset: "fullAccess",
        planMode: true,
      },
      effectiveModel: "gpt-5.2",
      effectiveReasoningEffort: "high",
    });
    store.applyEvent("thread-1", 3, { type: "titleChanged", title: "Renamed" });
    store.applyEvent("thread-1", 4, { type: "goalChanged", goal: null });
    const snapshot = useThreadStore.getState().threads["thread-1"].snapshot;
    expect(snapshot.seq).toBe(4);
    expect(snapshot.options.approvalPreset).toBe("fullAccess");
    expect(snapshot.effectiveModel).toBe("gpt-5.2");
    expect(snapshot.title).toBe("Renamed");
    expect(snapshot.goal).toBeNull();
  });

  it("does not downgrade a replica when a command returns an older snapshot", () => {
    const store = useThreadStore.getState();
    store.upsertSnapshot(makeSnapshot({ seq: 1, title: "Initial" }));
    expect(
      store.applyEvent("thread-1", 2, { type: "titleChanged", title: "Newer" }),
    ).toBe("applied");

    store.upsertSnapshot(makeSnapshot({ seq: 1, title: "Stale response" }));

    const snapshot = useThreadStore.getState().threads["thread-1"].snapshot;
    expect(snapshot.title).toBe("Newer");
    expect(snapshot.seq).toBe(2);
  });
});
