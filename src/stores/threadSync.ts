import { sessionScope } from "../lib/conversations";
import { normalizeError } from "../lib/errors";
import type { CoreEvent, RelayIpc, SessionScope } from "../lib/ipc";
import { useThreadStore } from "./threadStore";

type ThreadUpdate = Extract<CoreEvent, { type: "thread" }>;

interface Recovery {
  waiting: Map<number, ThreadUpdate>;
  inFlight: boolean;
}

export function createThreadSync(ipc: RelayIpc, invalidateSessions: (scope: SessionScope) => void) {
  // Only deltas that cannot yet be applied wait here. A full snapshot can
  // close a gap immediately, even while the recovery request is in flight.
  const pending = new Map<string, Recovery>();

  function apply({ threadId, seq, event }: ThreadUpdate) {
    const outcome = useThreadStore.getState().applyEvent(threadId, seq, event);
    if (
      outcome === "applied" &&
      (event.type === "titleChanged" || event.type === "archivedChanged")
    ) {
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
      store.upsertSnapshot(snapshot);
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
        (update.event.type === "optionsChanged" || update.event.type === "queueChanged")) return;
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
