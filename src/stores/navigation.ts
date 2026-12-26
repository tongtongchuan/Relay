import type { ItemPosition, ReadingState, SearchHit } from "../lib/ipc";

export type Viewport = Pick<ReadingState, "anchor" | "anchorIndex" | "atBottom" | "offset">;
export type Destination =
  | { kind: "newIndependent" }
  | { kind: "newProject"; projectId: number }
  | {
    kind: "session" | "archived";
    projectId: number | null;
    threadId: string;
    jump?: ItemPosition | SearchHit | "bottom";
    position?: Viewport;
  };

export type Direction = "back" | "forward";

export function destinationFor(projectId: number | null, threadId: string | null): Destination {
  if (threadId) return { kind: "session", projectId, threadId };
  return projectId == null ? { kind: "newIndependent" } : { kind: "newProject", projectId };
}

// Directional: a plain selection of this thread reuses the visit. Jumping
// from a plain visit to a message needs a Back entry for the old viewport.
export function canReuseVisit(previous: Destination, next: Destination) {
  if (previous.kind !== next.kind) return false;
  if ("threadId" in previous && "threadId" in next) {
    if (previous.threadId !== next.threadId) return false;
    const { jump } = previous;
    if (!next.jump || next.jump === jump) return true;
    return !!jump && jump !== "bottom" && next.jump !== "bottom" &&
      jump.turnId === next.jump.turnId && jump.itemId === next.jump.itemId &&
      (!("start" in next.jump) || ("start" in jump && jump.start === next.jump.start &&
        jump.attachmentIndex === next.jump.attachmentIndex));
  }
  return previous.kind === "newIndependent" ||
    (previous.kind === "newProject" && next.kind === "newProject" && previous.projectId === next.projectId);
}

export function captureDestination(current: Destination, readings: Record<string, ReadingState>): Destination {
  if (!("threadId" in current)) return current;
  const reading = readings[current.threadId];
  if (!reading) return current;
  const { anchor, anchorIndex, offset, atBottom } = reading;
  // History records a visit's viewport, independently of later visits to the
  // same conversation. An explicit jump remains the target of that visit.
  return { ...current, position: { anchor, anchorIndex, offset, atBottom } };
}
