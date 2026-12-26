import { useLayoutEffect, useRef, useState } from "react";
import { useI18n } from "../i18n";
import type { ItemPosition, ReadingState, TimelineItem } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { useAppStore } from "../stores/appStore";
import { initialReading, itemPosition, positionIndex, updateReading } from "../stores/reading";

export interface TimelineVisit {
  threadId: string;
  saved: ReadingState | null;
  archived?: boolean;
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

function unreadIndex(items: TimelineItem[], lastRead: ItemPosition | null) {
  if (lastRead) {
    const read = positionIndex(items, lastRead);
    if (read >= 0) return read + 1;
  }
  const turn = items.at(-1)?.turnId;
  return items.findIndex((item) => item.turnId === turn && item.kind.type !== "userMessage");
}

function visible(node: HTMLElement) {
  const app = useAppStore.getState();
  return document.visibilityState === "visible" && document.hasFocus() && node.clientHeight > 0
    && !app.settingsOpen && !app.quitPromptOpen && !app.activeSubagent
    && !document.querySelector('[role="dialog"]');
}

// A Timeline mounts once per visit, including jumps within the same thread.
export function useTimelinePosition(
  visit: TimelineVisit | undefined, items: TimelineItem[], activeTurnId: string | null,
) {
  const { t } = useI18n();
  const ipc = useIpc();
  const scrollerRef = useRef<HTMLDivElement>(null);
  const threadId = visit?.threadId;
  const archived = visit?.archived;
  const [initial] = useState(() => {
    const app = useAppStore.getState();
    const target = app.destination;
    const route = target && "threadId" in target && target.threadId === threadId ? target : null;
    const reading = (threadId && app.readings[threadId]) || visit?.saved || initialReading;
    const position = route?.position ?? reading;
    const jump = route?.jump;
    const anchor = jump === "bottom" ? null : jump ?? (position.atBottom ? null : position.anchor);
    return { reading, anchor, jump, offset: jump ? 20 : position.offset, index: jump ? null : position.anchorIndex };
  });
  const automatic = useAppStore((s) => threadId ? s.readings[threadId]?.autoUnread : false)
    ?? initial.reading.autoUnread;
  const lastRead = useAppStore((s) => threadId && s.readings[threadId] ? s.readings[threadId].lastRead : initial.reading.lastRead);
  const dialogs = useAppStore((s) => s.settingsOpen || s.quitPromptOpen);
  const [showLatest, setShowLatest] = useState(!!initial.anchor);
  const following = useRef(!initial.anchor);
  const restoring = useRef(!!initial.anchor);
  const corrected = useRef<number | null>(null);
  const warned = useRef(false);

  const target = initial.anchor ? positionIndex(items, initial.anchor) : -1;
  const highlight = initial.jump && initial.jump !== "bottom" ? target : -1;
  const divider = automatic ? unreadIndex(items, lastRead)
    : initial.reading.autoUnread ? unreadIndex(items, initial.reading.lastRead) : -1;

  useLayoutEffect(() => {
    const node = scrollerRef.current;
    if (!node) return;
    // Rows precede any request cards in the column. Use the live collection
    // so streaming updates do not require a selector scan of the entire thread.
    const rows = node.firstElementChild!.children;
    const top = () => node.getBoundingClientRect().top;

    const remember = () => {
      if (!threadId || !items.length || !node.clientHeight) return;
      const bottom = following.current;
      let index = 0;
      if (!bottom) {
        // The first intersecting row, including the partially visible one.
        let high = items.length - 1;
        const edge = top();
        while (index < high) {
          const mid = (index + high) >>> 1;
          if (rows[mid].getBoundingClientRect().bottom <= edge) index = mid + 1;
          else high = mid;
        }
      }
      const latestVisible = bottom || rows[items.length - 1].getBoundingClientRect().bottom <= top() + node.clientHeight;
      const read = latestVisible && !archived && !activeTurnId && visible(node)
        && useAppStore.getState().activeThreadId === threadId;
      updateReading(ipc, threadId, {
        atBottom: bottom,
        anchor: bottom ? null : itemPosition(items[index]),
        anchorIndex: bottom ? null : index,
        offset: bottom ? 0 : Math.round(rows[index].getBoundingClientRect().top - top()),
        ...(read ? { autoUnread: false, lastRead: itemPosition(items.at(-1)) } : {}),
      }, initial.reading, !read || !automatic);
    };

    const align = () => {
      if (following.current) {
        node.scrollTop = node.scrollHeight;
      } else if (restoring.current && initial.anchor && items.length) {
        const index = target >= 0 ? target : nearest(items, initial.anchor, initial.index);
        if (target < 0 && !warned.current) {
          warned.current = true;
          useAppStore.getState().showToast(t("timeline.positionMissing"));
        }
        const offset = target >= 0 ? initial.offset : 20;
        node.scrollTop += rows[index].getBoundingClientRect().top - top() - offset;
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
      setShowLatest(!following.current);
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
  }, [items, activeTurnId, threadId, archived, ipc, initial, target, automatic, dialogs, t]);

  const scrollToLatest = () => {
    const node = scrollerRef.current;
    if (!node) return;
    following.current = true;
    restoring.current = false;
    corrected.current = null;
    node.scrollTop = node.scrollHeight;
    node.dispatchEvent(new Event("scroll"));
    setShowLatest(false);
  };

  return { scrollerRef, showLatest, scrollToLatest, highlight, divider, automatic };
}
