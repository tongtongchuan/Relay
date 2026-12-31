import type { QueryClient } from "@tanstack/react-query";
import { sessionScope } from "../lib/conversations";
import { normalizeError } from "../lib/errors";
import type { CoreEvent, RelayIpc, SessionScope, ThreadSnapshot } from "../lib/ipc";
import { useAppStore } from "./appStore";
import { markCompleted, savedReading } from "./reading";
import { isActiveTurnStatus, useThreadStore } from "./threadStore";

type ThreadUpdate = Extract<CoreEvent, { type: "thread" }>;

interface Recovery {
  waiting: Map<number, ThreadUpdate>;
  inFlight: boolean;
}

// A command may refresh metadata at the current sequence. Streamed
// duplicates are ignored. Only a newer snapshot can complete a turn.
export function applySnapshot(ipc: RelayIpc, client: QueryClient, snapshot: ThreadSnapshot, eventSeq?: number) {
  const { threadId } = snapshot;
  const store = useThreadStore.getState();
  const previous = store.threads[threadId];
  if (eventSeq == null) {
    store.upsertSnapshot(snapshot);
  } else {
    const outcome = store.applyEvent(threadId, eventSeq, { type: "snapshot", snapshot });
    if (outcome !== "applied") return outcome;
  }
  if (previous && (eventSeq ?? snapshot.seq) > previous.snapshot.seq && !snapshot.readOnly &&
      !isActiveTurnStatus(snapshot.status) && !snapshot.activeTurnId) {
    const pendingNotification = previous.needsResync && useAppStore.getState().readings[threadId]?.autoUnread;
    if (isActiveTurnStatus(previous.snapshot.status) || pendingNotification) {
      markCompleted(threadId, ipc, savedReading(client, threadId));
    }
  }
  return "applied" as const;
}

export function createThreadSync(
  ipc: RelayIpc,
  client: QueryClient,
  invalidateSessions: (scope: SessionScope) => void,
) {
  // Only deltas that cannot yet be applied wait here. A full snapshot can
  // close a gap immediately, even while the recovery request is in flight.
  const pending = new Map<string, Recovery>();

  function apply({ threadId, seq, event }: ThreadUpdate) {
    if (event.type === "snapshot") return applySnapshot(ipc, client, event.snapshot, seq);
    const previous = useThreadStore.getState().threads[threadId]?.snapshot;
    const outcome = useThreadStore.getState().applyEvent(threadId, seq, event);
    // A queue or automatic goal can produce several replies before a single
    // desktop notification. Anchor unread on the first completed turn.
    if (outcome === "applied" && event.type === "statusChanged" && event.status === "idle" &&
        previous && !previous.readOnly && isActiveTurnStatus(previous.status)) {
      markCompleted(threadId, ipc, savedReading(client, threadId));
    }
    // External archive changes also publish sessionsChanged for the owner,
    // including when no live replica exists. Only advance the sequence here.
    if (outcome === "applied" && event.type === "titleChanged") {
      const { projectId } = useThreadStore.getState().threads[threadId].snapshot;
      invalidateSessions(sessionScope(projectId));
    }
    return outcome;
  }

  function replay(threadId: string, recovery: Recovery) {
    const updates = [...recovery.waiting.values()].sort((a, b) => a.seq - b.seq);
    for (const update of updates) {
      if (apply(update) === "gap") return update.seq;
      recovery.waiting.delete(update.seq);
    }
    pending.delete(threadId);
  }

  async function recover(threadId: string, recovery: Recovery, firstGap: number) {
    recovery.inFlight = true;
    const existing = useThreadStore.getState().threads[threadId];
    try {
      const snapshot = existing
        ? await ipc.threadResync(threadId)
        : await ipc.threadOpen(threadId);
      if (pending.get(threadId) !== recovery) return;
      const store = useThreadStore.getState();
      if (existing && !store.threads[threadId]) {
        pending.delete(threadId);
        return;
      }
      applySnapshot(ipc, client, snapshot);
    } catch (error) {
      if (pending.get(threadId) !== recovery) return;
      const store = useThreadStore.getState();
      if (!store.threads[threadId]) pending.delete(threadId);
      else if (replay(threadId, recovery) !== undefined) {
        store.resyncFailed(threadId, normalizeError(error).message);
      }
      return;
    } finally {
      recovery.inFlight = false;
    }
    const nextGap = replay(threadId, recovery);
    // Request again only for a later gap. A stale reply must not cause a loop.
    if (nextGap !== undefined && nextGap > firstGap) {
      void recover(threadId, recovery, nextGap);
    }
  }

  function receive(update: ThreadUpdate) {
    const { threadId } = update;
    let recovery = pending.get(threadId);
    // Stored edits are also published without a live runtime. They should
    // update an existing replica, never launch Codex for a closed thread.
    if (!recovery && !useThreadStore.getState().threads[threadId] &&
        (update.event.type === "optionsChanged" || update.event.type === "queueChanged" ||
          update.event.type === "archivedChanged")) return;
    const outcome = apply(update);
    if (outcome === "gap") {
      if (!recovery) {
        recovery = { waiting: new Map(), inFlight: false };
        pending.set(threadId, recovery);
      }
      recovery.waiting.set(update.seq, update);
      if (!recovery.inFlight) void recover(threadId, recovery, update.seq);
    } else if (recovery && outcome === "applied") {
      replay(threadId, recovery);
    }
  }

  return { receive, dispose: () => pending.clear() };
}
