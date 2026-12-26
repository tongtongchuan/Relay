import type { QueryClient } from "@tanstack/react-query";
import { resolveLanguage, translate } from "../i18n";
import { normalizeError } from "../lib/errors";
import type { ItemPosition, ReadingState, RelayIpc, SessionSummary, TimelineItem } from "../lib/ipc";
import { useAppStore } from "./appStore";
import { useThreadStore } from "./threadStore";

export const initialReading: ReadingState = {
  anchor: null, anchorIndex: null, offset: 0, atBottom: true,
  lastRead: null, manualUnread: false, autoUnread: false,
};

export function itemPosition(item?: TimelineItem): ItemPosition | null {
  return item ? { itemId: item.id, turnId: item.turnId ?? "" } : null;
}

export function positionIndex(items: TimelineItem[], position: ItemPosition) {
  return items.findIndex((item) => item.id === position.itemId && (item.turnId ?? "") === position.turnId);
}

export function isUnread(reading?: ReadingState | null) {
  return !!(reading?.manualUnread || reading?.autoUnread);
}

export function savedReading(client: QueryClient, threadId: string) {
  return client.getQueriesData<SessionSummary[]>({ queryKey: ["sessions"] })
    .flatMap(([, rows]) => rows ?? [])
    .find(({ session }) => session.threadId === threadId)?.session.readingState;
}

export function markCompleted(threadId: string, ipc: RelayIpc, saved?: ReadingState | null) {
  const reading = useAppStore.getState().readings[threadId] ?? saved;
  const replica = useThreadStore.getState().threads[threadId];
  if (reading?.autoUnread && (reading.firstUnread || replica?.needsResync)) return;
  // A completion notification can arrive before the missing timeline rows.
  // Record unread immediately, but only anchor it to synchronized history.
  const items = replica && !replica.needsResync ? replica.snapshot.items : [];
  const last = reading?.lastRead ? positionIndex(items, reading.lastRead) : -1;
  const turn = items.at(-1)?.turnId;
  const first = last >= 0 ? items[last + 1]
    : items.find((item) => item.turnId === turn && item.kind.type !== "userMessage");
  updateReading(ipc, threadId, { autoUnread: true, firstUnread: itemPosition(first) ?? undefined }, saved);
}

interface PendingReading {
  timer?: ReturnType<typeof setTimeout>;
  writing?: Promise<void>;
  next?: ReadingState;
  failed?: ReadingState;
}

const pending = new WeakMap<RelayIpc, Map<string, PendingReading>>();

// Scroll updates are coalesced. Each thread has at most one write in flight.
// Completion and manual edits merge into the latest in-memory viewport.
function save(ipc: RelayIpc, threadId: string, entry: PendingReading) {
  clearTimeout(entry.timer);
  if (entry.writing || !entry.next) return;
  const reading = entry.next;
  entry.next = undefined;
  entry.failed = undefined;
  entry.writing = ipc.readingSave(threadId, reading).catch((error) => {
    // A newer pending state already includes this edit. Deleted threads no
    // longer have a reading position and must not prevent shutdown.
    if (entry.next || normalizeError(error).code === "thread.not_found") return;
    entry.failed = reading;
    const app = useAppStore.getState();
    app.showToast(translate(resolveLanguage(app.settings?.language), "timeline.saveError"), "error");
  }).finally(() => {
    entry.writing = undefined;
    if (entry.next) save(ipc, threadId, entry);
    else if (!entry.failed) pending.get(ipc)?.delete(threadId);
  });
}

export function updateReading(
  ipc: RelayIpc, threadId: string, change: Partial<ReadingState>,
  stored?: ReadingState | null, debounce = false,
) {
  const app = useAppStore.getState();
  const before = app.readings[threadId] ?? stored ?? initialReading;
  const reading = { ...before, ...change };
  if (app.readings[threadId] && JSON.stringify(before) === JSON.stringify(reading)) return;
  const unread = isUnread(reading);
  useAppStore.setState({
    readings: { ...app.readings, [threadId]: reading },
    unreadThreads: app.unreadThreads[threadId] === unread ? app.unreadThreads
      : { ...app.unreadThreads, [threadId]: unread },
  });
  let writes = pending.get(ipc);
  if (!writes) pending.set(ipc, writes = new Map());
  const entry: PendingReading = writes.get(threadId) ?? {};
  writes.set(threadId, entry);
  entry.failed = undefined;
  entry.next = reading;
  clearTimeout(entry.timer);
  if (debounce) entry.timer = setTimeout(() => save(ipc, threadId, entry), 200);
  else save(ipc, threadId, entry);
}

export async function flushReadings(ipc: RelayIpc) {
  const writes = pending.get(ipc);
  // One retry per failed snapshot per flush. Leave persistent failures
  // available for the next explicit quit, update or background flush.
  const retried = new Set<ReadingState>();
  while (writes?.size) {
    for (const [id, entry] of writes) {
      if (entry.failed) {
        if (retried.has(entry.failed)) {
          throw { code: "reading.unsaved", message: "Could not save the reading position" };
        }
        retried.add(entry.failed);
        entry.next = entry.failed;
      }
      save(ipc, id, entry);
    }
    await Promise.all(Array.from(writes.values(), (entry) => entry.writing));
  }
}
