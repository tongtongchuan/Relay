import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { projectTarget, sessionTarget } from "../lib/conversations";
import type { RelayIpc, ThreadSnapshot } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { makeSnapshot, sampleModes, sampleModels, sampleSettings, createMockIpc } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Composer } from "./Composer";

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
});

function setup(snapshot: ThreadSnapshot | null = makeSnapshot(), overrides?: Partial<RelayIpc>) {
  const target = snapshot ? sessionTarget(snapshot.threadId) : projectTarget(1);
  const { ipc } = renderWithProviders(<Composer target={target} draft={null} snapshot={snapshot}
    models={sampleModels} collaborationModes={sampleModes} />, { ipc: createMockIpc(overrides) });
  const editor = screen.getByRole("textbox");
  const send = (value: string) => {
    fireEvent.change(editor, { target: { value } });
    fireEvent.keyDown(editor, { key: "Enter" });
  };
  return { editor, ipc, send };
}

it("never sends a partially loaded file completion and distinguishes failed searches", async () => {
  const { editor, ipc, send } = setup(undefined, { filesSearch: async () => { throw Error("offline"); } });
  send("read @src");
  expect(editor).toHaveValue("read @src");
  expect(await screen.findByText("Could not load suggestions")).toBeVisible();
  fireEvent.keyDown(editor, { key: "Escape" });
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("offers skills by name and inserts them without sending", async () => {
  const { editor, ipc, send } = setup(undefined, { composerInspect: async () =>
    ({ kind: "skills", skills: [{ name: "docs", description: "Write docs" }] }) });
  send("Use $do");
  await screen.findByText("$docs");
  fireEvent.keyDown(editor, { key: "Tab" });
  expect(editor).toHaveValue("Use $docs ");
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("shows account and context details locally, then sends an unknown command verbatim", async () => {
  const inspect = vi.fn<RelayIpc["composerInspect"]>(async () => ({ kind: "status", context: { used: 30, capacity: 100, source: "historical" },
    windows: [{ resetsAt: 10, usedPercent: 20, windowDurationMins: 300 }], error: null }));
  const { ipc, send } = setup(undefined, { composerInspect: inspect });
  send("/status");
  expect(await screen.findByText("30 / 100 tokens · 30%")).toBeVisible();
  expect(screen.getByText("Context used · Last recorded")).toBeVisible();
  expect(screen.getByText(/Resets/)).toBeVisible();
  expect(screen.getByText(/80%/)).toBeVisible();
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  fireEvent.keyDown(document, { key: "Escape" });
  send("/my-tool go");
  await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledOnce());
  expect(ipc.draftsSave).toHaveBeenCalledWith(sessionTarget("thread-1"), expect.objectContaining({text: "/my-tool go"}));
});

it("updates an open /status from the same thread without reloading quota", async () => {
  const snapshot = makeSnapshot({ contextUsage: { used: 30, capacity: 100, source: "historical" } });
  const store = useThreadStore.getState();
  store.upsertSnapshot(snapshot);
  const { ipc, send } = setup(snapshot);
  send("/status");
  expect(await screen.findByText("30 / 100 tokens · 30%")).toBeVisible();
  act(() => {
    store.applyEvent(snapshot.threadId, 2, {
      type: "contextUsageChanged", usage: { used: 240, capacity: 10000, source: "live" },
    });
    store.upsertSnapshot(makeSnapshot({ threadId: "other", contextUsage: null }));
  });
  expect(screen.getByText("Context used · Live")).toBeVisible();
  expect(screen.getByText("240 / 10,000 tokens · 2.4%")).toBeVisible();
  act(() => { store.applyEvent(snapshot.threadId, 3, { type: "contextUsageChanged", usage: null }); });
  expect(screen.getByText(/No context usage/)).toBeVisible();
  expect(screen.queryByText(/240/)).toBeNull();
  expect(ipc.composerInspect).toHaveBeenCalledOnce();
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("keeps the last measurement when capacity and account limits are unavailable", async () => {
  useAppStore.getState().setSettings({ ...sampleSettings, language: "zhCn" });
  const { send } = setup(undefined, { composerInspect: async () => ({
    kind: "status", context: { used: 17, capacity: null, source: "historical" }, windows: [], error: "offline",
  }) });
  send("/status");
  expect(await screen.findByText("17 个 token · 上下文上限未知")).toBeVisible();
  expect(screen.getByText("已用上下文 · 最近记录")).toBeVisible();
  expect(screen.queryByText(/%/)).toBeNull();
  expect(screen.getByText("offline")).toBeVisible();
});

it("explains why a new draft has no context usage", async () => {
  const { send } = setup(null);
  send("/status");
  expect(await screen.findByText(/after a conversation starts/)).toBeVisible();
});

it("strips the inline plan command before delivering to an existing thread", async () => {
  const { ipc, send } = setup();
  send("/plan Sketch the migration");
  await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledOnce());
  expect(ipc.threadSetOptions).toHaveBeenCalledWith("thread-1", expect.objectContaining({planMode: true}));
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(sessionTarget("thread-1"),
    expect.objectContaining({text: "Sketch the migration"}));
});

it.each(["/plan", "/model", "/permissions", "/fork"])("keeps a locked %s command editable", (command) => {
  const { editor, ipc, send } = setup(makeSnapshot({ status: "running", activeTurnId: "turn" }));
  send(command);
  expect(editor).toHaveValue(command);
  expect(screen.getByRole("alert")).toBeVisible();
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(ipc.threadSetOptions).not.toHaveBeenCalled();
});

it("starts a new thread with only the objective, then sets the goal once", async () => {
  const { ipc, send } = setup(null);
  send("/goal Run checks");
  await waitFor(() => expect(ipc.threadSetGoal).toHaveBeenCalledWith(expect.any(String), "Run checks"));
  expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(projectTarget(1), expect.objectContaining({ text: "Run checks", startGoal: true }), expect.any(Number));
});

it("keeps only goal text visible and supports goal commands during a turn", async () => {
  const goal = { threadId: "thread-1", objective: "Ship", status: "active", tokenBudget: null, tokensUsed: 777,
    timeUsedSeconds: 0, createdAt: 1, updatedAt: 1 };
  const { editor, ipc, send } = setup(makeSnapshot({ status: "running", activeTurnId: "turn", goal }));
  expect(screen.getByText("Ship")).toBeVisible();
  expect(screen.queryByText(/777/)).toBeNull();
  send("/goal edit");
  expect(editor).toHaveValue("/goal Ship");
  send("/goal pause");
  await waitFor(() => expect(editor).toHaveValue(""));
  expect(ipc.threadSetGoalPaused).toHaveBeenCalledWith("thread-1", true);
  send("/goal clear");
  await waitFor(() => expect(ipc.threadClearGoal).toHaveBeenCalledWith("thread-1"));
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("consumes a restored /plan draft even before the first keystroke", async () => {
  const target = projectTarget(1);
  const draft = { target, revision: 42, updatedAt: 1, input: { text: "/plan", attachments: [] } };
  const { ipc } = renderWithProviders(<Composer target={target} draft={draft} snapshot={null}
    models={sampleModels} collaborationModes={sampleModes} />, { ipc: createMockIpc() });
  const editor = screen.getByRole("textbox");
  expect(editor).toHaveValue("/plan");
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(editor).toHaveValue(""));
  expect(ipc.threadStart).not.toHaveBeenCalled();
});

it("keeps Plan after deleting a draft and turns it off only on command", async () => {
  const { editor, ipc, send } = setup(null);
  send("/plan");
  fireEvent.change(editor, { target: { value: "discard" } });
  fireEvent.change(editor, { target: { value: "" } });
  expect(screen.getByText("Plan mode")).toBeVisible();
  send("/plan");
  expect(screen.queryByText("Plan mode")).toBeNull();
  send("/plan");
  fireEvent.change(editor, { target: { value: "discard" } });
  fireEvent.change(editor, { target: { value: "" } });
  send("actual task");
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1),
    expect.objectContaining({ text: "actual task", options: expect.objectContaining({ planMode: true }) }),
    expect.any(Number)));
});
