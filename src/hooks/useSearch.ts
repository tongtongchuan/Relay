import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { trimSearch } from "../lib/highlight";
import { FIND_PAGE_SIZE, TEMPORARY_PLAN_PREFIX } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import type { ItemPosition, TimelineItem } from "../lib/ipc";
import { positionIndex } from "../stores/reading";

// Keep the query key on the current input even while debouncing. Results for
// the previous text must never become selectable after a late completion.
export function useSettledQuery(text: string) {
  const [settled, setSettled] = useState("");
  useEffect(() => {
    const timer = setTimeout(() => setSettled(text), 130);
    return () => clearTimeout(timer);
  }, [text]);
  return !text || settled === text;
}

export function useThreadMatches(threadId: string | undefined, text: string, offset: number, includeTools = false) {
  const ipc = useIpc();
  const ready = useSettledQuery(text);
  return useQuery({
    queryKey: [...queryKeys.threadMatches(threadId), text, offset, includeTools],
    queryFn: () => ipc.threadFind(threadId!, text, offset, includeTools),
    enabled: !!threadId && !!text && ready,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
  });
}

export function useFind(threadId: string | undefined) {
  const request = useAppStore((s) => threadId && s.findRequest);
  const [text, setText] = useState("");
  const [index, setIndex] = useState(0);
  const offset = Math.floor(index / FIND_PAGE_SIZE) * FIND_PAGE_SIZE;
  const query = request ? trimSearch(text) : "";
  const matches = useThreadMatches(threadId, query, offset, true);
  const total = matches.data?.total ?? 0;
  const current = index < total ? index : 0;
  if (matches.data && index !== current) setIndex(current);
  return {
    request, text, query, total, current,
    pending: !!query && matches.isPending,
    failed: matches.isError,
    retry: matches.refetch,
    hit: query ? matches.data?.hits[current - offset] : undefined,
    change: (value: string) => { setText(value); setIndex(0); },
    move: (by: number) => { if (total) setIndex((current + by + total) % total); },
    close: () => useAppStore.getState().setFindOpen(false),
  };
}

const itemKey = (item: TimelineItem) => JSON.stringify([item.turnId, item.id]);
const byId = (items: TimelineItem[]) => new Map(items.map((item) => [itemKey(item), item]));
const temporaryPlan = (item: TimelineItem) => item.kind.type === "plan" && item.turnId != null
  && item.id === TEMPORARY_PLAN_PREFIX + item.turnId;

// The store replaces edited items immutably. Only substitute a body when
// that exact version failed to render its hit and hasn't been edited since.
function withHistory(
  history: { items: TimelineItem[]; original: Map<string, TimelineItem> },
  live: TimelineItem[], shortened: Set<TimelineItem>,
) {
  const current = byId(live);
  const merged: TimelineItem[] = [];
  for (const item of history.items) {
    const id = itemKey(item);
    const latest = current.get(id);
    const original = history.original.get(id);
    current.delete(id);
    // Temporary plans exist only in the live runtime. An old cut must never
    // put one back after the final plan arrived or a removal was applied.
    if (!latest && (original || temporaryPlan(item))) continue;
    merged.push(latest && !shortened.has(latest) ? latest : item);
  }
  for (const item of current.values()) merged.push(item);
  const finalPlans = new Set(merged.filter((item) => item.kind.type === "plan" && !temporaryPlan(item))
    .map((item) => item.turnId));
  return merged.filter((item) => !temporaryPlan(item) || !finalPlans.has(item.turnId));
}

export function useSearchHistory(threadId: string | undefined, live: TimelineItem[], target: ItemPosition | null) {
  const ipc = useIpc();
  const [shortened, setShortened] = useState(() => new Set<TimelineItem>());
  const replica = target && live[positionIndex(live, target)];
  const missing = !!threadId && !!target && (!replica || shortened.has(replica));
  const history = useQuery({
    queryKey: ["search-history", threadId],
    queryFn: async () => ({ original: byId(live), ...await ipc.threadHistory(threadId!) }),
    enabled: missing,
    retry: false,
    gcTime: 0,
    staleTime: Infinity,
  });
  const items = useMemo(() => history.data ? withHistory(history.data, live, shortened) : live,
    [history.data, live, shortened]);
  const loadBody = useCallback(() => {
    if (replica) setShortened((previous) => new Set(previous).add(replica));
  }, [replica]);
  const unchanged = replica && (!history.data || history.data.original.get(itemKey(replica)) === replica);
  return {
    items,
    turns: history.data?.turns,
    waiting: missing && history.isPending,
    failed: missing && history.isError,
    retry: history.refetch,
    loadBody: threadId && unchanged && !missing ? loadBody : undefined,
  };
}
