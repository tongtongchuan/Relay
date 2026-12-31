import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import type { Draft, RelayIpc, TimelineItem } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { findEditor, gate } from "../test/workspace";
import { Timeline } from "./Timeline";
import { Workspace } from "./Workspace";

const items: TimelineItem[] = [
  { id: "prompt", turnId: "one", createdAt: 1, kind: { type: "userMessage", text: "Initial prompt", attachments: [] } },
  { id: "middle", turnId: "one", createdAt: 2, kind: { type: "assistantMessage", text: "Checking…" } },
  { id: "steer", turnId: "one", createdAt: 3, kind: { type: "userMessage", text: "Clarification", attachments: [] } },
  { id: "final", turnId: "one", createdAt: 4, kind: { type: "assistantMessage", text: "All done" } },
  { id: "next", turnId: "two", createdAt: 5, kind: { type: "userMessage", text: "Later input", attachments: [] } },
];

beforeEach(() => {
  useAppStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
  useThreadStore.getState().reset();
});

it("requires a turn choice for intermediate replies and Steer and does nothing on cancellation", async () => {
  const onFork = vi.fn(async () => makeSnapshot());
  const goal = {
    threadId: "thread-1", objective: "Finish later", status: "active", tokensUsed: 0,
    tokenBudget: null, timeUsedSeconds: 0, createdAt: 1, updatedAt: 1,
  };
  renderWithProviders(<Timeline snapshot={makeSnapshot({ items, goal })} onFork={onFork} sharedFolder />);
  const choose = (id: string) => fireEvent.click(within(screen.getByTestId("timeline-item-" + id))
    .getByRole("button", { name: "Fork at a turn boundary" }));
  choose("middle");
  expect(screen.getByText(/including messages and actions after this one/)).toBeVisible();
  expect(screen.getByText(/File changes are visible in both/)).toBeVisible();
  expect(screen.getByText(/keeps the current Goal/)).toBeVisible();
  fireEvent.keyDown(window, { key: "Escape" });
  expect(onFork).not.toHaveBeenCalled();
  choose("steer");
  fireEvent.click(screen.getByRole("button", { name: "Before this turn" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(onFork).toHaveBeenCalledExactlyOnceWith({
    position: { turnId: "one", itemId: "steer" }, boundary: "beforeTurn",
  });
  choose("middle");
  fireEvent.click(screen.getByRole("button", { name: "Include entire turn" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(onFork).toHaveBeenLastCalledWith({
    position: { turnId: "one", itemId: "middle" }, boundary: "throughTurn",
  });
});

it("disables missing positions and busy conversations and prevents retry after an uncertain write", async () => {
  const delay = gate();
  const onFork = vi.fn(async () => {
    await delay.wait;
    throw { code: "fork.created", message: "created", detail: "fork-id" };
  });
  const snapshot = makeSnapshot({ items: [{ ...items[0], turnId: null }, items[3]] });
  const { rerender } = renderWithProviders(<Timeline snapshot={snapshot} onFork={onFork} forkBusy />);
  for (const button of screen.getAllByRole("button", { name: /Wait for this conversation/ })) {
    expect(button).toBeDisabled();
  }
  rerender(<Timeline snapshot={snapshot} onFork={onFork} />);
  expect(screen.getByRole("button", { name: /no stable fork boundary/ })).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "Fork through this reply" }));
  const fork = screen.getByRole("button", { name: "Fork" });
  fireEvent.click(fork);
  expect(fork).toBeDisabled();
  fireEvent.click(fork);
  expect(onFork).toHaveBeenCalledExactlyOnceWith({
    position: { turnId: "one", itemId: "final" }, boundary: "throughReply",
  });
  await act(async () => delay.release());
  expect(screen.getByRole("alert")).toHaveTextContent(/Check this thread.*fork-id/);
  expect(screen.queryByRole("button", { name: "Fork" })).toBeNull();
});

it("opens the carried draft without sending, jumps to the renamed source and returns to the fork", async () => {
  const forkPosition = { turnId: "one", itemId: "prompt" };
  const fork = makeSessionSummary({
    title: "Branch", session: makeSession({ threadId: "branch", forkedFrom: "thread-1", forkPosition }),
  });
  let created = false;
  let originalDraft: Draft | null = null;
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "independent" ? [] : created
      ? [fork, makeSessionSummary({ title: "Renamed source" })] : [makeSessionSummary({ title: "Source" })],
    threadOpen: async () => makeSnapshot({ items }),
    threadFork: vi.fn(async () => {
      created = true;
      return makeSnapshot({ threadId: "branch", title: "Branch" });
    }),
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, input) => {
      originalDraft = { target, input, updatedAt: 1, revision: 1 };
      return originalDraft;
    }),
    draftsGet: async (target) => target.kind === "session" && target.threadId === "branch"
      ? { target, input: { text: "Initial prompt", attachments: [] }, updatedAt: 1, revision: 2 }
      : originalDraft,
  });
  renderWithProviders(<Workspace />, { ipc });
  fireEvent.click(await screen.findByText("Source"));
  const first = within(await screen.findByTestId("timeline-item-prompt"));
  fireEvent.change(await findEditor(), { target: { value: "Unsent source draft" } });
  fireEvent.click(first.getByRole("button", { name: /Fork before this message/ }));
  expect(screen.getByText(/Nothing will be sent automatically/)).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Fork" }));
  const link = await screen.findByRole("button", { name: "Forked from Renamed source" });
  expect(ipc.threadFork).toHaveBeenCalledExactlyOnceWith("thread-1", { position: forkPosition, boundary: "beforeInput" });
  await waitFor(async () => expect(await findEditor()).toHaveValue("Initial prompt"));
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(ipc.threadStart).not.toHaveBeenCalled();
  fireEvent.click(link);
  expect(useAppStore.getState().destination).toMatchObject({ threadId: "thread-1", jump: forkPosition });
  await waitFor(async () => expect(await findEditor()).toHaveValue("Unsent source draft"));
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  await waitFor(async () => expect(await findEditor()).toHaveValue("Initial prompt"));
});

it("opens an archived source at the selected item without resuming it", async () => {
  const forkPosition = { turnId: "one", itemId: "final" };
  const branch = makeSessionSummary({
    title: "Survivor", session: makeSession({ forkedFrom: "source", forkPosition }),
  });
  const source = makeSessionSummary({
    title: "Original", session: makeSession({ threadId: "source", archivedAt: 1000 }),
  });
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [branch, source] : [],
    threadReadArchived: vi.fn(async () => ({ items, turns: [] })),
  });
  renderWithProviders(<Workspace />, { ipc });
  fireEvent.click(await screen.findByText("Survivor"));
  fireEvent.click(await screen.findByRole("button", { name: "Forked from Original" }));
  expect(await screen.findByTestId("timeline-item-final")).toHaveAttribute("data-highlighted", "true");
  expect(ipc.threadReadArchived).toHaveBeenCalledWith("source");
  expect(ipc.threadOpen).not.toHaveBeenCalledWith("source");
  expect(screen.queryByRole("button", { name: "Fork through this reply" })).toBeNull();
});

it("keeps the fork attribution when its source disappears", async () => {
  const row = makeSessionSummary({ title: "Survivor", session: makeSession({ forkedFrom: "deleted" }) });
  renderWithProviders(<Workspace />, { ipc: createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [row] : [],
  }) });
  fireEvent.click(await screen.findByText("Survivor"));
  expect(await screen.findByText("Forked from an unavailable conversation")).toBeVisible();
  expect(screen.queryByRole("button", { name: /Forked from/ })).toBeNull();
});

it("lets the user refresh and reselect a legacy message after a position mismatch", async () => {
  const live = { ...items[0], id: "live-id" };
  const saved = { ...live, id: "item-1" };
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title: "Legacy" })] : [],
    threadOpen: async () => makeSnapshot({ items: [live] }),
    threadResync: vi.fn<RelayIpc["threadResync"]>(async () => makeSnapshot({ seq: 2, items: [saved] }))
      .mockRejectedValueOnce(new Error("Could not refresh history")),
    threadFork: vi.fn<RelayIpc["threadFork"]>(async (_, point) => {
      if (point?.position.itemId !== saved.id) throw { code: "fork.position", message: "Stale ID" };
      return makeSnapshot({ threadId: "branch" });
    }),
  });
  renderWithProviders(<Workspace />, { ipc });
  fireEvent.click(await screen.findByText("Legacy"));
  const select = async (id: string) => {
    const row = within(await screen.findByTestId("timeline-item-" + id));
    fireEvent.click(row.getByRole("button", { name: /Fork before this message/ }));
    fireEvent.click(screen.getByRole("button", { name: "Fork" }));
  };
  await select(live.id);
  const refresh = await screen.findByRole("button", { name: "Refresh history" });
  expect(screen.queryByRole("button", { name: "Fork" })).toBeNull();
  expect(ipc.threadResync).not.toHaveBeenCalled();
  fireEvent.click(refresh);
  expect(await screen.findByText("Could not refresh history")).toBeVisible();
  expect(screen.queryByRole("button", { name: "Fork" })).toBeNull();
  expect(ipc.threadResync).toHaveBeenCalledExactlyOnceWith("thread-1");
  fireEvent.click(refresh);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.threadResync).toHaveBeenCalledTimes(2);
  expect(ipc.threadFork).toHaveBeenCalledTimes(1);
  await select(saved.id);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.threadFork).toHaveBeenCalledTimes(2);
  expect(ipc.threadFork).toHaveBeenLastCalledWith("thread-1", {
    position: { turnId: "one", itemId: "item-1" }, boundary: "beforeInput",
  });
});
