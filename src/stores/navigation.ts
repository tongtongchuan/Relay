import type { ItemPosition, ReadingState } from "../lib/ipc";

export type Viewport = Pick<ReadingState, "anchor" | "anchorIndex" | "atBottom" | "offset">;
export type Destination =
  | { kind: "newIndependent" }
  | { kind: "newProject"; projectId: number }
  | {
    kind: "session" | "archived";
    projectId: number | null;
    threadId: string;
    jump?: ItemPosition | "bottom";
    position?: Viewport;
  };

export type Direction = "back" | "forward";

export function destinationFor(projectId: number | null, threadId: string | null): Destination {
  if (threadId) return { kind: "session", projectId, threadId };
  return projectId == null ? { kind: "newIndependent" } : { kind: "newProject", projectId };
}

export function sameDestination(a: Destination, b: Destination) {
  if (a.kind !== b.kind) return false;
  if ("threadId" in a && "threadId" in b) {
    if (a.threadId !== b.threadId) return false;
    if (!b.jump || b.jump === a.jump) return true;
    return !!a.jump && a.jump !== "bottom" && b.jump !== "bottom" &&
      a.jump.turnId === b.jump.turnId && a.jump.itemId === b.jump.itemId;
  }
  return a.kind === "newIndependent" ||
    (a.kind === "newProject" && b.kind === "newProject" && a.projectId === b.projectId);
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
