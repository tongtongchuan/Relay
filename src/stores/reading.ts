import { resolveLanguage, translate } from "../i18n";
import type { ItemPosition, ReadingState, RelayIpc, TimelineItem } from "../lib/ipc";
import { useAppStore } from "./appStore";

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

interface PendingReading {
  timer?: ReturnType<typeof setTimeout>;
  writing?: Promise<void>;
  next?: ReadingState;
}

const pending = new WeakMap<RelayIpc, Map<string, PendingReading>>();

// Scroll updates are coalesced. Each thread has at most one write in flight.
// Completion and manual edits merge into the latest in-memory viewport.
function save(ipc: RelayIpc, threadId: string, entry: PendingReading) {
  clearTimeout(entry.timer);
  if (entry.writing || !entry.next) return;
  const reading = entry.next;
  entry.next = undefined;
  entry.writing = ipc.readingSave(threadId, reading).catch(() => {
    const app = useAppStore.getState();
    app.showToast(translate(resolveLanguage(app.settings?.language), "timeline.saveError"), "error");
  }).finally(() => {
    entry.writing = undefined;
    if (entry.next) save(ipc, threadId, entry);
    else pending.get(ipc)?.delete(threadId);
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
  entry.next = reading;
  clearTimeout(entry.timer);
  if (debounce) entry.timer = setTimeout(() => save(ipc, threadId, entry), 200);
  else save(ipc, threadId, entry);
}

export async function flushReadings(ipc: RelayIpc) {
  const writes = pending.get(ipc);
  while (writes?.size) {
    for (const [id, entry] of writes) save(ipc, id, entry);
    await Promise.all(Array.from(writes.values(), (entry) => entry.writing));
  }
}
