import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTimelineRows } from "./useTimelineRows";
import { useSearchHistory } from "./useSearch";
import { useI18n } from "../i18n";
import type { SearchHit, ItemPosition, ReadingState, TimelineItem, TurnBoundary } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { initialReading, itemPosition, positionIndex, updateReading } from "../stores/reading";

export interface TimelineVisit {
  threadId: string;
  saved: ReadingState | null;
  archived?: boolean;
}

function isSearchHit(position: ItemPosition): position is SearchHit {
  return "compactStart" in position;
}

// Prefer another item of the same turn. If the turn itself disappeared,
// use the old index, or a nearby turn for chronological (UUIDv7) IDs.
function nearest(items: TimelineItem[], position: ItemPosition, index: number | null) {
  const sameTurn = items.findIndex((item) => item.turnId === position.turnId);
  if (sameTurn >= 0) return sameTurn;
  if (index != null) return Math.min(index, items.length - 1);
  const next = items.findIndex((item) => item.turnId && item.turnId > position.turnId);
  return next >= 0 ? next : items.length - 1;
}

function unreadIndex(items: TimelineItem[], { lastRead, firstUnread }: Pick<ReadingState, "lastRead" | "firstUnread">) {
  if (firstUnread) {
    const first = positionIndex(items, firstUnread);
    if (first >= 0) return first;
  }
  if (lastRead) {
    const read = positionIndex(items, lastRead);
    if (read >= 0) return read + 1;
  }
  return items.findIndex((item) => item.kind.type !== "userMessage");
}

function visible(node: HTMLElement) {
  const app = useAppStore.getState();
  return document.visibilityState === "visible" && document.hasFocus() && node.clientHeight > 0
    && !app.settingsOpen && !app.quitPromptOpen && !app.activeSubagent
    && !document.querySelector('[role="dialog"]');
}

// Reset positioning for a visit without remounting pending answers and cards.
export function useTimelinePosition(
  visit: TimelineVisit | undefined, replicaItems: TimelineItem[], turns: TurnBoundary[],
  activeTurnId: string | null, findHit?: SearchHit,
) {
  const { t } = useI18n();
  const ipc = useIpc();
  const scrollerRef = useRef<HTMLDivElement>(null);
  const threadId = visit?.threadId;
  const archived = visit?.archived;
  const needsResync = useThreadStore((s) => !!threadId && s.threads[threadId]?.needsResync);
  const route = useAppStore((state) => {
    const target = state.destination;
    return target && "threadId" in target && target.threadId === threadId ? target : null;
  });
  const [saved] = useState(visit?.saved);
  const initial = useMemo(() => {
    const reading = (threadId && useAppStore.getState().readings[threadId]) || saved || initialReading;
    const position = route?.position ?? reading;
    const jump = route?.jump;
    const anchor = jump === "bottom" ? null : jump ?? (position.atBottom ? null : position.anchor);
    return { reading, anchor, jump, offset: jump ? 20 : position.offset, index: jump ? null : position.anchorIndex };
  }, [threadId, route, saved]);
  // Avoid rerendering every message on each pixel of scroll.
  const readingFor = (state: ReturnType<typeof useAppStore.getState>) =>
    (threadId && state.readings[threadId]) || initial.reading;
  const automatic = useAppStore((s) => readingFor(s).autoUnread);
  const firstUnread = useAppStore((s) => readingFor(s).firstUnread);
  const lastRead = useAppStore((s) => readingFor(s).lastRead);
  const dialogs = useAppStore((s) => s.settingsOpen || s.quitPromptOpen);
  const [scroll, setScroll] = useState({
    visit: initial, showLatest: !!initial.anchor, findHit, searched: !!findHit,
  });
  if (scroll.visit !== initial || scroll.findHit !== findHit) {
    const sameVisit = scroll.visit === initial;
    setScroll({
      visit: initial, findHit,
      searched: !!findHit || (sameVisit && scroll.searched),
      showLatest: !!findHit || (sameVisit ? scroll.showLatest : !!initial.anchor),
    });
  }
  const { showLatest } = scroll;
  const following = useRef(!initial.anchor);
  const restoring = useRef(!!initial.anchor);
  const corrected = useRef<number | null>(null);
  const warned = useRef(false);

  const anchor = findHit ?? initial.anchor;
  const history = useSearchHistory(archived ? undefined : threadId, replicaItems, anchor);
  const { items, waiting, loadBody } = history;
  const target = anchor ? positionIndex(items, anchor) : -1;
  const jump = scroll.searched ? findHit : initial.jump;
  const reveal = jump && jump !== "bottom" ? jump : undefined;
  const { rows: layout, folded, toggle } = useTimelineRows(items, turns, history.turns, activeTurnId, target, reveal);
  const highlight = reveal ? target : -1;
  const hit = reveal && isSearchHit(reveal) ? reveal : undefined;
  // Keep only the boundary actually seen in this visit. Manual read and
  // subsequent replies must never resurrect an old saved divider.
  const [seen, setSeen] = useState<{ visit: typeof initial; first: ItemPosition; last: ItemPosition }>();
  const pendingDivider = automatic && !needsResync ? unreadIndex(items, { lastRead, firstUnread }) : -1;
  const divider = automatic ? pendingDivider
    : seen?.visit === initial && seen.last.turnId === lastRead?.turnId && seen.last.itemId === lastRead.itemId
      ? positionIndex(items, seen.first) : -1;

  useLayoutEffect(() => {
    following.current = !initial.anchor;
    restoring.current = !!initial.anchor;
    corrected.current = null;
    warned.current = false;
  }, [initial]);

  useLayoutEffect(() => {
    if (!findHit) return;
    following.current = false;
    restoring.current = true;
    corrected.current = null;
    warned.current = false;
    // Closing Find or editing the query leaves the viewport at the last hit.
    return () => { restoring.current = false; };
  }, [findHit]);

  useLayoutEffect(() => {
    const node = scrollerRef.current;
    if (!node) return;
    // Rows precede any request cards in the column. Use the live collection
    // so streaming updates do not require a selector scan of the entire thread.
    const rows = node.firstElementChild!.children;
    const top = () => node.getBoundingClientRect().top;

    const remember = () => {
      if (!threadId || !layout.length || !node.clientHeight) return;
      const bottom = following.current;
      let index = 0;
      if (!bottom) {
        // The first intersecting row, including the partially visible one.
        let high = layout.length - 1;
        const edge = top();
        while (index < high) {
          const mid = (index + high) >>> 1;
          if (rows[mid].getBoundingClientRect().bottom <= edge) index = mid + 1;
          else high = mid;
        }
      }
      const latestVisible = bottom || rows[layout.length - 1].getBoundingClientRect().bottom <= top() + node.clientHeight;
      const replica = useThreadStore.getState().threads[threadId];
      const read = latestVisible && !archived && !activeTurnId && visible(node)
        && !replica?.needsResync && (!replica || replica.snapshot.items === replicaItems)
        && useAppStore.getState().activeThreadId === threadId;
      const latest = itemPosition(items.at(-1));
      const first = itemPosition(items[pendingDivider]);
      if (read && first && latest) setSeen({ visit: initial, first, last: latest });
      updateReading(ipc, threadId, {
        atBottom: bottom,
        anchor: bottom ? null : itemPosition(items[layout[index].index]),
        anchorIndex: bottom ? null : layout[index].index,
        offset: bottom ? 0 : Math.round(rows[index].getBoundingClientRect().top - top()),
        ...(read ? { autoUnread: false, firstUnread: undefined, lastRead: latest } : {}),
      }, initial.reading, !read || !automatic);
    };

    const align = () => {
      if (waiting) return;
      if (following.current) {
        node.scrollTop = node.scrollHeight;
      } else if (restoring.current && anchor && items.length) {
        const original = target >= 0 ? target : nearest(items, anchor, initial.index);
        const index = layout.findIndex((row) => row.index === (folded.get(original) ?? original));
        if (target < 0 && !warned.current) {
          warned.current = true;
          useAppStore.getState().showToast(t("timeline.positionMissing"));
        }
        const mark = rows[index].querySelector("mark");
        // The same ID can refer to a summary. Check the rendered occurrence
        // because Markdown source offsets differ from visible text offsets.
        if (hit && target >= 0 && !folded.has(target) && !mark && loadBody) {
          loadBody();
          return;
        }
        const output = mark?.closest<HTMLElement>("[data-tool-output]");
        if (mark && output) {
          output.scrollTop += mark.getBoundingClientRect().top - output.getBoundingClientRect().top - 32;
          output.scrollLeft += mark.getBoundingClientRect().left - output.getBoundingClientRect().left - 24;
        }
        const offset = mark ? Math.round(node.clientHeight * 0.3) : target >= 0 && !findHit ? initial.offset : 20;
        node.scrollTop += (mark ?? rows[index]).getBoundingClientRect().top - top() - offset;
        const overflow = mark?.closest("pre, table")?.closest(".overflow-x-auto");
        if (mark && overflow) {
          overflow.scrollLeft += mark.getBoundingClientRect().left - overflow.getBoundingClientRect().left - 24;
        }
      } else {
        return;
      }
      corrected.current = node.scrollTop;
      remember();
    };
    const onScroll = () => {
      if (corrected.current === node.scrollTop) return;
      corrected.current = null;
      restoring.current = false;
      following.current = node.scrollHeight - node.scrollTop - node.clientHeight < 48;
      const showLatest = !following.current;
      setScroll((prev) => prev.showLatest === showLatest ? prev : { ...prev, showLatest });
      remember();
    };
    const stopCorrection = () => { restoring.current = false; };
    align();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(align);
    observer?.observe(node);
    if (node.firstElementChild) observer?.observe(node.firstElementChild);
    node.addEventListener("scroll", onScroll);
    node.addEventListener("wheel", stopCorrection);
    node.addEventListener("touchstart", stopCorrection);
    window.addEventListener("focus", remember);
    document.addEventListener("visibilitychange", remember);
    return () => {
      observer?.disconnect();
      node.removeEventListener("scroll", onScroll);
      node.removeEventListener("wheel", stopCorrection);
      node.removeEventListener("touchstart", stopCorrection);
      window.removeEventListener("focus", remember);
      document.removeEventListener("visibilitychange", remember);
    };
  }, [items, layout, folded, anchor, findHit, hit, waiting, loadBody, replicaItems, activeTurnId, threadId, archived, ipc, initial, target, automatic, pendingDivider, needsResync, dialogs, t]);

  const scrollToLatest = () => {
    const node = scrollerRef.current;
    if (!node) return;
    following.current = true;
    restoring.current = false;
    corrected.current = null;
    node.scrollTop = node.scrollHeight;
    node.dispatchEvent(new Event("scroll"));
    setScroll((prev) => ({ ...prev, showLatest: false }));
  };

  return { history, layout, toggle, reveal, hit, scrollerRef, showLatest, scrollToLatest, highlight,
    divider: folded.get(divider) ?? divider, automatic };
}
