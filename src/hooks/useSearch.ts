import { useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useIpc } from "../lib/ipc/context";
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

export function useThreadMatches(threadId: string | undefined, text: string, offset: number) {
  const ipc = useIpc();
  const ready = useSettledQuery(text);
  return useQuery({
    queryKey: ["search", "thread", threadId, text, offset],
    queryFn: () => ipc.threadFind(threadId!, text, offset),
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
  const offset = Math.floor(index / 50) * 50;
  const query = request ? text.trim() : "";
  const matches = useThreadMatches(threadId, query, offset);
  const total = matches.data?.total ?? 0;
  const current = index < total ? index : 0;
  if (matches.data && index !== current) setIndex(current);
  return {
    request, text, total, current,
    pending: !!query && matches.isPending,
    failed: matches.isError,
    retry: matches.refetch,
    hit: query ? matches.data?.hits[current - offset] : undefined,
    change: (value: string) => { setText(value); setIndex(0); },
    move: (by: number) => { if (total) setIndex((current + by + total) % total); },
    close: () => useAppStore.getState().setFindOpen(false),
  };
}

// An active runtime may contain only the tail. Fill gaps from P06, keeping
// newer live items and pending requests in the runtime's own replica.
function withHistory(history: TimelineItem[], live: TimelineItem[]) {
  const key = (item: TimelineItem) => JSON.stringify([item.turnId, item.id]);
  const current = new Map(live.map((item) => [key(item), item]));
  const finalPlans = new Set(live.filter((item) =>
    item.kind.type === "plan" && item.id !== "plan-" + item.turnId).map((item) => item.turnId));
  const merged = history.filter((item) =>
    item.kind.type !== "plan" || !finalPlans.has(item.turnId) || item.id !== "plan-" + item.turnId
  ).map((item) => {
    const id = key(item);
    const latest = current.get(id);
    current.delete(id);
    return latest ?? item;
  });
  return [...merged, ...current.values()];
}

export function useSearchHistory(threadId: string | undefined, live: TimelineItem[], target: ItemPosition | null) {
  const ipc = useIpc();
  const missing = !!threadId && !!target && positionIndex(live, target) < 0;
  const history = useQuery({
    queryKey: ["search-history", threadId],
    queryFn: () => ipc.threadHistory(threadId!),
    enabled: missing,
    retry: false,
    gcTime: 0,
    staleTime: Infinity,
  });
  const items = useMemo(() => history.data ? withHistory(history.data, live) : live, [history.data, live]);
  return { items, waiting: missing && history.isPending, failed: missing && history.isError, retry: history.refetch };
}
