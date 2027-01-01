import { create } from "zustand";
import { projectTarget, sessionTarget, targetKey } from "../lib/conversations";

import type {
  ThreadEvent,
  ThreadLifecycleStatus,
  ThreadOptionsUpdate,
  ThreadSnapshot,
  TimelineItem,
  TimelineItemKind,
} from "../lib/ipc";

export interface ThreadReplica {
  snapshot: ThreadSnapshot;
  expectedSeq: number;
  // A command reply may confirm options ahead of the rest of the stream.
  optionsSeq: number;
  needsResync: boolean;
  lastError: string | null;
  notice: { message: string; willRetry: boolean } | null;
}

export type ReduceOutcome = "applied" | "duplicate" | "gap";

export interface ReduceResult {
  replica: ThreadReplica;
  outcome: ReduceOutcome;
}

export function createThreadReplica(snapshot: ThreadSnapshot, previous?: ThreadReplica): ThreadReplica {
  const newer = previous && previous.optionsSeq > snapshot.seq ? previous : null;
  return {
    snapshot: newer ? { ...snapshot, options: newer.snapshot.options } : snapshot,
    optionsSeq: newer?.optionsSeq ?? snapshot.seq,
    expectedSeq: snapshot.seq + 1,
    needsResync: false,
    lastError: snapshot.lastError ?? null,
    notice: null,
  };
}

function appendDeltaToItem(item: TimelineItem, delta: string): TimelineItem {
  let kind: TimelineItemKind = item.kind;
  switch (kind.type) {
    case "assistantMessage":
      kind = { ...kind, text: kind.text + delta };
      break;
    case "reasoning":
      kind = { ...kind, content: kind.content + delta };
      break;
    case "plan":
      kind = { ...kind, text: kind.text + delta };
      break;
    case "commandExecution":
      kind = { ...kind, output: (kind.output ?? "") + delta };
      break;
    default:
      break;
  }
  return { ...item, kind };
}

function applyToSnapshot(snapshot: ThreadSnapshot, event: ThreadEvent, seq: number): ThreadSnapshot {
  switch (event.type) {
    case "snapshot":
      return { ...event.snapshot, seq };
    case "turnUpdated": {
      const turns = snapshot.turns.some((turn) => turn.id === event.turn.id)
        ? snapshot.turns.map((turn) => turn.id === event.turn.id ? event.turn : turn)
        : [...snapshot.turns, event.turn];
      return { ...snapshot, turns, seq };
    }
    case "timelineItemUpsert": {
      const index = snapshot.items.findIndex((item) => item.id === event.item.id);
      const items =
        index >= 0
          ? snapshot.items.map((item, idx) => (idx === index ? event.item : item))
          : [...snapshot.items, event.item];
      return { ...snapshot, items, seq };
    }
    case "timelineItemDelta": {
      const items = snapshot.items.map((item) =>
        item.id === event.itemId ? appendDeltaToItem(item, event.delta) : item,
      );
      return { ...snapshot, items, seq };
    }
    case "timelineItemRemove":
      return {
        ...snapshot,
        items: snapshot.items.filter((item) => item.id !== event.itemId),
        seq,
      };
    case "statusChanged":
      return {
        ...snapshot,
        status: event.status,
        activeTurnId: event.activeTurnId,
        lastInterrupted: event.status === "interrupted",
        lastError: event.error ?? null,
        seq,
      };
    case "pendingRequestsChanged":
      return { ...snapshot, pendingRequests: event.pendingRequests, seq };
    case "contextUsageChanged":
      return { ...snapshot, contextUsage: event.usage, seq };
    case "goalChanged":
      return { ...snapshot, goal: event.goal, goalContinuationDeferred: event.goalContinuationDeferred ?? false, seq };
    case "queueChanged":
      return { ...snapshot, queue: event.items, seq };
    case "projectLocationChanged":
      return { ...snapshot, projectCwd: event.cwd, folderRevision: event.folderRevision, seq };
    case "optionsChanged":
      return {
        ...snapshot,
        options: event.options,
        effectiveModel: event.effectiveModel,
        effectiveReasoningEffort: event.effectiveReasoningEffort,
        seq,
      };
    case "titleChanged":
      return { ...snapshot, title: event.title, seq };
    case "archivedChanged":
    case "notice":
      return { ...snapshot, seq };
  }
}

export function reduceThreadEvent(
  replica: ThreadReplica,
  seq: number,
  event: ThreadEvent,
): ReduceResult {
  if (seq < replica.expectedSeq) {
    return { replica, outcome: "duplicate" };
  }
  if (event.type === "snapshot") {
    return {
      replica: createThreadReplica({ ...event.snapshot, seq }, replica),
      outcome: "applied",
    };
  }
  if (seq > replica.expectedSeq) {
    return {
      replica: { ...replica, needsResync: true },
      outcome: "gap",
    };
  }

  const isOptions = event.type === "optionsChanged";
  const snapshot = isOptions && seq < replica.optionsSeq
    ? { ...replica.snapshot, seq }
    : applyToSnapshot(replica.snapshot, event, seq);
  let lastError = replica.needsResync ? null : replica.lastError;
  let notice = replica.notice;

  if (event.type === "statusChanged") {
    if (event.status === "error") {
      lastError = event.error ?? lastError;
    } else if (event.status === "running" || event.status === "idle") {
      lastError = null;
      if (event.status === "running") notice = null;
    }
  } else if (event.type === "notice") {
    notice = { message: event.message, willRetry: event.willRetry };
  }
  // Something arrived or the turn ended, so Codex is no longer trying again.
  const arrived = event.type === "timelineItemUpsert" || event.type === "timelineItemDelta";
  const ended = event.type === "statusChanged" && !isActiveTurnStatus(event.status);
  if ((arrived || ended) && notice?.willRetry) notice = null;

  return {
    replica: {
      snapshot,
      optionsSeq: isOptions ? Math.max(seq, replica.optionsSeq) : replica.optionsSeq,
      expectedSeq: seq + 1,
      needsResync: false,
      lastError,
      notice,
    },
    outcome: "applied",
  };
}

interface ThreadStoreState {
  threads: Record<string, ThreadReplica>;
  upsertSnapshot: (snapshot: ThreadSnapshot) => void;
  confirmOptions: (threadId: string, update: ThreadOptionsUpdate) => void;
  applyEvent: (threadId: string, seq: number, event: ThreadEvent) => ReduceOutcome;
  resyncFailed: (threadId: string, error: string) => void;
  clearError: (threadId: string) => void;
  clearNotice: (threadId: string) => void;
  removeThread: (threadId: string) => void;
  reset: () => void;
}

export const useThreadStore = create<ThreadStoreState>((set, get) => ({
  threads: {},

  upsertSnapshot: (snapshot) => {
    set((state) => {
      const existing = state.threads[snapshot.threadId];
      if (existing && existing.snapshot.seq > snapshot.seq) {
        return state;
      }
      return {
        threads: {
          ...state.threads,
          [snapshot.threadId]: createThreadReplica(snapshot, existing),
        },
      };
    });
  },

  // Do not advance expectedSeq here. Timeline and lifecycle events between
  // the last snapshot and the acknowledgement still need to be applied.
  confirmOptions: (threadId, { options, seq }) => {
    set((state) => {
      const replica = state.threads[threadId];
      if (!replica || seq <= replica.optionsSeq) return state;
      const snapshot = { ...replica.snapshot, options };
      return {
        threads: { ...state.threads, [threadId]: { ...replica, snapshot, optionsSeq: seq } },
      };
    });
  },

  applyEvent: (threadId, seq, event) => {
    const replica = get().threads[threadId];
    if (!replica) {
      if (event.type === "snapshot") {
        set((state) => ({
          threads: {
            ...state.threads,
            [threadId]: createThreadReplica({ ...event.snapshot, seq }),
          },
        }));
        return "applied";
      }
      return "gap";
    }
    const result = reduceThreadEvent(replica, seq, event);
    if (result.outcome === "applied") {
      set((state) => ({
        threads: {
          ...state.threads,
          [threadId]: result.replica,
        },
      }));
    } else if (result.outcome === "gap" && !replica.needsResync) {
      set((state) => ({
        threads: {
          ...state.threads,
          [threadId]: result.replica,
        },
      }));
    }
    return result.outcome;
  },

  resyncFailed: (threadId, error) => {
    set((state) => {
      const replica = state.threads[threadId];
      if (!replica?.needsResync) return state;
      return {
        threads: {
          ...state.threads,
          [threadId]: { ...replica, lastError: error },
        },
      };
    });
  },

  clearError: (threadId) => {
    set((state) => {
      const replica = state.threads[threadId];
      if (!replica || !replica.lastError) return state;
      return {
        threads: {
          ...state.threads,
          [threadId]: { ...replica, lastError: null },
        },
      };
    });
  },

  clearNotice: (threadId) => {
    set((state) => {
      const replica = state.threads[threadId];
      if (!replica || !replica.notice) return state;
      return {
        threads: {
          ...state.threads,
          [threadId]: { ...replica, notice: null },
        },
      };
    });
  },

  removeThread: (threadId) => {
    set((state) => {
      if (!(threadId in state.threads)) return state;
      const threads = { ...state.threads };
      delete threads[threadId];
      return { threads };
    });
  },

  reset: () => set({ threads: {} }),
}));

export function isRunningStatus(status: ThreadLifecycleStatus): boolean {
  return status === "starting" || status === "running";
}

export function isWaitingStatus(status: ThreadLifecycleStatus): boolean {
  return status === "waitingApproval" || status === "waitingInput";
}

export function waitingCount(replica?: ThreadReplica): number {
  return replica?.snapshot.pendingRequests.filter(({ kind }) => kind.type !== "userInput" || kind.isBlocking).length ?? 0;
}

export function isWaiting(replica?: ThreadReplica) {
  return !!replica && (waitingCount(replica) > 0 || isWaitingStatus(replica.snapshot.status));
}

export function isThreadBusy(snapshot: ThreadSnapshot) {
  return isActiveTurnStatus(snapshot.status) || !!snapshot.activeTurnId || snapshot.pendingRequests.length > 0 ||
    (snapshot.status === "idle" && snapshot.goal?.status === "active" &&
      !snapshot.goalContinuationDeferred && !snapshot.lastInterrupted && !snapshot.options.planMode);
}

export function projectBusy(
  projectId: number, threads: Record<string, ThreadReplica>, submitting: ReadonlySet<string>,
) {
  return submitting.has(targetKey(projectTarget(projectId))) || Object.values(threads).some(({ snapshot }) =>
    !snapshot.readOnly && snapshot.projectId === projectId &&
    (isThreadBusy(snapshot) || submitting.has(targetKey(sessionTarget(snapshot.threadId)))));
}

export function idleBlocker(replica?: ThreadReplica) {
  if (!replica) return null;
  if (isWaiting(replica)) return "sidebar.archiveWaiting";
  if (replica.snapshot.status === "starting") return "sidebar.archiveStarting";
  return isThreadBusy(replica.snapshot) ? "sidebar.archiveRunning" : null;
}

export function isActiveTurnStatus(status: ThreadLifecycleStatus): boolean {
  return isRunningStatus(status) || isWaitingStatus(status);
}
