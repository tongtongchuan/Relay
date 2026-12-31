import { useMemo, useState } from "react";
import { TEMPORARY_PLAN_PREFIX, type FileDiff, type ItemPosition, type TimelineItem, type TurnBoundary } from "../lib/ipc";

export type TurnDiff = { aggregate?: string; files: FileDiff[] };

interface Row {
  // Always index the unabridged history for reading anchors, forks and jumps.
  index: number;
  hidden: boolean;
  work?: { turn: TurnBoundary; open: boolean; canFold: boolean };
  diff?: TurnDiff;
}

function execution(item: TimelineItem, final: boolean) {
  switch (item.kind.type) {
    case "userMessage":
    case "contextCompaction":
    case "image":
      return false;
    case "assistantMessage":
      return item.phase === "commentary" || (!item.phase && !final);
    case "plan":
      return item.id === TEMPORARY_PLAN_PREFIX + item.turnId;
    default:
      return true;
  }
}

function layout(
  items: TimelineItem[], turns: TurnBoundary[], history: TurnBoundary[] | undefined,
  active: string | null, expanded: Set<string>,
) {
  const headers = new Map(history?.map((turn) => [turn.id, turn]));
  for (const turn of turns) headers.set(turn.id, turn);
  const rows: Row[] = [];
  const folded = new Map<number, number>();
  for (let first = 0; first < items.length;) {
    const id = items[first].turnId;
    const turn = id && headers.get(id);
    let end = first + 1;
    while (end < items.length && items[end].turnId === id) end++;
    if (!turn) {
      for (; first < end; first++) rows.push({ index: first, hidden: false });
      continue;
    }
    const canFold = turn.status === "completed" && id !== active;
    const open = !canFold || expanded.has(turn.id);
    const files: FileDiff[] = [];
    let final = -1;
    let firstWork = -1;
    for (let i = first; i < end; i++) {
      const { kind, phase } = items[i];
      if (kind.type === "assistantMessage" && kind.text && phase !== "commentary") final = i;
      if (turn.diff == null && kind.type === "fileChange" && kind.status === "completed") {
        files.push(...kind.files);
      }
    }
    for (let i = first; i < end; i++) {
      const inside = execution(items[i], i === final);
      if (inside && firstWork === -1) firstWork = i;
      if (inside && !open) {
        folded.set(i, firstWork);
        if (firstWork !== i) continue;
      }
      const row: Row = { index: i, hidden: inside && !open };
      if (i === firstWork || (i === end - 1 && firstWork < 0 && turn.resolved?.length)) {
        row.work = { turn, canFold, open };
      }
      rows.push(row);
    }
    if (id !== active && ["completed", "failed", "interrupted"].includes(turn.status)
      && (turn.diff?.trim() || files.length)) {
      // Keep Diff as its own row. Folding the last tool must not remount it.
      rows.push({ index: end - 1, hidden: false, diff: { aggregate: turn.diff, files } });
    }
    first = end;
  }
  return { rows, folded };
}

export function useTimelineRows(
  items: TimelineItem[], turns: TurnBoundary[], history: TurnBoundary[] | undefined,
  active: string | null, target: number, jump: ItemPosition | undefined,
) {
  const [expanded, setExpanded] = useState(() => new Set<string>());
  const [revealed, setRevealed] = useState<ItemPosition>();
  const { rows, folded } = useMemo(() => layout(items, turns, history, active, expanded),
    [items, turns, history, active, expanded]);

  // Reveal before the positioning layout effect runs. A later manual toggle
  // is respected until the next jump, even during streaming updates.
  if (jump !== revealed) {
    if (jump && folded.has(target)) {
      setRevealed(jump);
      setExpanded(new Set(expanded).add(jump.turnId));
    } else if (revealed) setRevealed(undefined);
  }
  const toggle = (id: string) => setExpanded((previous) => {
    const next = new Set(previous);
    if (!next.delete(id)) next.add(id);
    return next;
  });
  return { rows, folded, toggle };
}
