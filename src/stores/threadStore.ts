import { create } from "zustand";

import type {
  ThreadEvent,
  ThreadLifecycleStatus,
  ThreadOptions,
  ThreadSnapshot,
  TimelineItem,
  TimelineItemKind,
} from "../lib/ipc";

export interface ThreadReplica {
  snapshot: ThreadSnapshot;
  expectedSeq: number;
  needsResync: boolean;
  lastError: string | null;
  notice: string | null;
}

export type ReduceOutcome = "applied" | "duplicate" | "gap";

export interface ReduceResult {
  replica: ThreadReplica;
  outcome: ReduceOutcome;
}

export function createThreadReplica(snapshot: ThreadSnapshot): ThreadReplica {
  return {
    snapshot,
    expectedSeq: snapshot.seq + 1,
    needsResync: false,
    lastError: null,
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
        seq,
      };
    case "pendingRequestsChanged":
      return { ...snapshot, pendingRequests: event.pendingRequests, seq };
    case "goalChanged":
      return { ...snapshot, goal: event.goal, seq };
    case "queueChanged":
      return { ...snapshot, queue: event.items, seq };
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
      replica: {
        snapshot: { ...event.snapshot, seq },
        expectedSeq: seq + 1,
        needsResync: false,
        lastError: null,
        notice: null,
      },
      outcome: "applied",
    };
  }
  if (seq > replica.expectedSeq) {
    return {
      replica: { ...replica, needsResync: true },
      outcome: "gap",
    };
  }

  const snapshot = applyToSnapshot(replica.snapshot, event, seq);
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
    notice = event.message;
  }

  return {
    replica: {
      snapshot,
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
  confirmOptions: (threadId: string, base: ThreadOptions, saved: ThreadOptions) => void,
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
          [snapshot.threadId]: createThreadReplica(snapshot),
        },
      };
    });
  },

  // The reply can precede the event or be the only acknowledgement while
  // disconnected. A newer snapshot or options event supersedes this reply.
  confirmOptions: (threadId, base, saved) => {
    set((state) => {
      const replica = state.threads[threadId];
      if (!replica || replica.snapshot.options !== base) return state;
      const snapshot = { ...replica.snapshot, options: saved };
      return { threads: { ...state.threads, [threadId]: { ...replica, snapshot } } };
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

export function isActiveTurnStatus(status: ThreadLifecycleStatus): boolean {
  return isRunningStatus(status) || isWaitingStatus(status);
}
