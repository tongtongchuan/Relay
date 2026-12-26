import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useCoreEvents } from "../hooks/useCoreEvents";
import { useShortcuts } from "../hooks/useShortcuts";
import { useThreadActions } from "../hooks/useThreadActions";
import { sessionTarget, targetKey } from "../lib/conversations";
import type { CoreEvent, Draft, ReadingState, RelayIpc, TimelineItem } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { initialReading } from "../stores/reading";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { pasteImages } from "../test/pasteImages";
import { renderWithProviders } from "../test/render";
import { findEditor, gate } from "../test/workspace";
import { Workspace } from "./Workspace";

function App() {
  useCoreEvents();
  const actions = useThreadActions();
  useShortcuts(actions, true);
  return <Workspace />;
}

const project = sessionTarget("project");
const independent = sessionTarget("solo");
const items: TimelineItem[] = Array.from({ length: 10 }, (_, i) => ({
  turnId: "turn-" + i, id: "item-" + i, createdAt: i,
  kind: { type: "assistantMessage", text: "Message " + i },
}));

function setup(overrides: Partial<RelayIpc> = {}) {
  const drafts = new Map<string, Draft>();
  const readings = new Map<string, ReadingState>();
  let revision = 0;
  let publish!: (event: CoreEvent) => void;
  let quit!: (running: boolean) => void;
  let hide!: () => void;
  const ipc = createMockIpc({
    subscribe: async (handler) => { publish = handler; return () => undefined; },
    subscribeQuitRequested: async (handler) => { quit = handler; return () => undefined; },
    subscribeHiding: async (handler) => { hide = handler; return () => undefined; },
    sessionsList: async (scope) => {
      const solo = scope.kind === "independent";
      const threadId = solo ? "solo" : "project";
      const session = makeSession({
        threadId, projectId: solo ? null : 1, directoryId: solo ? 7 : null,
        readingState: readings.get(threadId) ?? null,
      });
      return [makeSessionSummary({ session, title: solo ? "Travel" : "Budget" })];
    },
    threadOpen: async (threadId) => makeSnapshot({ threadId, items, projectId: threadId === "solo" ? null : 1 }),
    draftsGet: async (target) => drafts.get(targetKey(target)) ?? null,
    draftsListTargets: async () => Array.from(drafts.values(), (draft) => draft.target),
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, input) => {
      const saved = { target, input, revision: ++revision, updatedAt: revision };
      drafts.set(targetKey(target), saved);
      return saved;
    }),
    readingSave: vi.fn<RelayIpc["readingSave"]>(async (id, reading) => { readings.set(id, reading); }),
    ...overrides,
  });
  return { ipc, drafts, readings, hide: () => hide(), quit: () => quit(false),
    complete: () => publish({ type: "notification", notification: {
      kind: "turnCompleted", threadId: "project", title: "Done", body: "Done", requestId: null,
    } }),
  };
}

function restart() {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings({ ...sampleSettings, lastProjectId: 1, lastThreadId: "project" });
}

beforeEach(restart);
afterEach(() => vi.restoreAllMocks());

it("restores session text, a backward selection and a late paste after switching and restarting", async () => {
  const paste = gate();
  const app = setup({
    attachmentSave: async (name) => {
      await paste.wait;
      return { id: "a", name, path: "/tmp/a.png", mimeType: "image/png" };
    },
  });
  const view = renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor() as HTMLTextAreaElement;
  fireEvent.change(editor, { target: { value: "会议 @report.md" } });
  editor.focus();
  editor.setSelectionRange(1, 6, "backward");
  fireEvent.select(editor);
  pasteImages(editor, "a.png");
  fireEvent.click(screen.getByText("Travel"));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  const other = await findEditor();
  fireEvent.change(other, { target: { value: "Japan" } });
  act(app.hide);
  await act(async () => paste.release());
  await waitFor(() => expect(app.drafts.get(targetKey(project))?.input).toMatchObject({
    text: "会议 @report.md", selection: { anchor: 6, focus: 1 }, attachments: [{ name: "a.png" }],
  }));
  expect(other).toHaveValue("Japan");
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledWith(false));
  expect(app.drafts.get(targetKey(independent))?.input).toMatchObject({ text: "Japan", attachments: [] });
  view.unmount();
  restart();
  renderWithProviders(<App />, { ipc: { ...app.ipc } });
  const restored = await screen.findByDisplayValue("会议 @report.md") as HTMLTextAreaElement;
  expect(restored.selectionStart).toBe(1);
  expect(restored.selectionEnd).toBe(6);
  expect(restored.selectionDirection).toBe("backward");
  expect(screen.getByText("a.png")).toBeVisible();
  expect(screen.getAllByText("Draft")).toHaveLength(2);
});

it("keeps the edited range when an older session read supplies its attachments", async () => {
  const reading = gate();
  const app = setup({
    draftsGet: async (target) => {
      if (target.kind !== "session") return null;
      await reading.wait;
      return {
        target, revision: 4, updatedAt: 1,
        input: { text: "old", selection: { anchor: 0, focus: 0 },
          attachments: [{ id: "a", name: "old.png", path: "/tmp/old.png", mimeType: null }] },
      };
    },
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor() as HTMLTextAreaElement;
  fireEvent.change(editor, { target: { value: "writing" } });
  editor.focus();
  editor.setSelectionRange(2, 5);
  fireEvent.select(editor);
  await act(async () => reading.release());
  await screen.findByText("old.png");
  expect(editor).toHaveValue("writing");
  expect(editor.selectionStart).toBe(2);
  expect(editor.selectionEnd).toBe(5);
  act(app.quit);
  await waitFor(() => expect(app.drafts.get(targetKey(project))?.input.selection).toEqual({ anchor: 2, focus: 5 }));
});

it("serializes delivery across remounts and preserves the next edit after a late acceptance", async () => {
  const ack = gate();
  const saving = gate();
  let revision = 0;
  const app = setup({
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, input) => {
      if (input.text === "first") await saving.wait;
      return { target, input, revision: ++revision, updatedAt: 1 };
    }),
    threadSubmitDraft: vi.fn<RelayIpc["threadSubmitDraft"]>(async () => {
      await ack.wait;
      return { type: "turnStarted", turnId: "turn" };
    }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "first" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  fireEvent.click(screen.getByText("Travel"));
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  const returned = await screen.findByDisplayValue("first");
  fireEvent.keyDown(returned, { key: "Enter" });
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
  await act(async () => saving.release());
  await waitFor(() => expect(app.ipc.threadSubmitDraft).toHaveBeenCalledExactlyOnceWith("project", 1, { type: "send" }));
  fireEvent.change(returned, { target: { value: "second" } });
  fireEvent.blur(window);
  await waitFor(() => expect(app.ipc.draftsSave).toHaveBeenLastCalledWith(project, expect.objectContaining({ text: "second" })));
  await act(async () => ack.release());
  expect(returned).toHaveValue("second");
  expect(app.ipc.draftsClear).not.toHaveBeenCalled();
});

// jsdom has no layout. Model a 300px viewport and stable 100px item boxes.
function layout() {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(300);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(1000);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const node = this.closest("#thread-timeline");
    const top = 100 * Number(this.dataset.timelineIndex ?? 0) - (node && node !== this ? node.scrollTop : 0);
    return new DOMRect(0, top, 600, 100);
  });
}

it("restores the visible row and acknowledges new replies only at the focused bottom", async () => {
  layout();
  const focus = vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const app = setup();
  app.readings.set("project", {
    ...initialReading, atBottom: false, offset: -25, anchor: { turnId: "turn-2", itemId: "item-2" },
    lastRead: { turnId: "turn-7", itemId: "item-7" },
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  const scroller = await screen.findByTestId("timeline-scroller", {}, { timeout: 4000 });
  expect(scroller.scrollTop).toBe(225);
  act(app.complete);
  expect(await screen.findByRole("button", { name: "New messages" })).toBeVisible();
  expect(screen.getByTestId("timeline-item-item-8")).toHaveTextContent("Unread messages");
  expect(scroller.scrollTop).toBe(225);
  focus.mockReturnValue(false);
  fireEvent.click(screen.getByRole("button", { name: "New messages" }));
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
  focus.mockReturnValue(true);
  fireEvent.focus(window);
  await waitFor(() => expect(app.readings.get("project")).toMatchObject({
    autoUnread: false, atBottom: true, lastRead: { itemId: "item-9" },
  }));
  fireEvent.contextMenu(screen.getByText("Budget"));
  fireEvent.click(screen.getByText("Mark as unread"));
  fireEvent.focus(window);
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
  fireEvent.contextMenu(screen.getByText("Budget"));
  fireEvent.click(screen.getByText("Mark as read"));
  expect(useAppStore.getState().unreadThreads.project).toBe(false);
});

it("prioritizes explicit jumps, stops correcting after user scroll and traverses visits without pushing duplicates", async () => {
  layout();
  const app = setup();
  renderWithProviders(<App />, { ipc: app.ipc });
  const original = await screen.findByTestId("timeline-scroller", {}, { timeout: 4000 });
  expect(original.scrollTop).toBe(1000);
  original.scrollTop = 315;
  fireEvent.scroll(original);
  act(() => useAppStore.getState().navigate({
    kind: "session", projectId: 1, threadId: "project", jump: { turnId: "turn-5", itemId: "item-5" },
  }));
  expect(screen.getByTestId("timeline-scroller").scrollTop).toBe(480);
  expect(screen.getByTestId("timeline-item-item-5")).toHaveAttribute("data-highlighted");
  const jumped = screen.getByTestId("timeline-scroller");
  jumped.scrollTop = 142;
  fireEvent.scroll(jumped);
  act(() => useThreadStore.getState().upsertSnapshot(makeSnapshot({ threadId: "project", seq: 2, items: [...items] })));
  expect(jumped.scrollTop).toBe(142);
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true, isComposing: true });
  expect(useAppStore.getState().forward).toHaveLength(0);
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(screen.getByTestId("timeline-scroller").scrollTop).toBe(315);
  fireEvent.mouseDown(window, { button: 4 });
  expect(screen.getByTestId("timeline-scroller").scrollTop).toBe(480);
  expect(useAppStore.getState().back).toHaveLength(1);
  expect(useAppStore.getState().forward).toHaveLength(0);
});

it("restores a background completion and falls back near a removed item without discarding unread", async () => {
  layout();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const app = setup();
  const view = renderWithProviders(<App />, { ipc: app.ipc });
  const scroller = await screen.findByTestId("timeline-scroller", {}, { timeout: 4000 });
  scroller.scrollTop = 232;
  fireEvent.scroll(scroller);
  fireEvent.click(screen.getByText("Travel"));
  act(app.complete);
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledWith(false));
  expect(app.readings.get("project")).toMatchObject({
    anchor: { itemId: "item-2" }, anchorIndex: 2, offset: -32, atBottom: false, autoUnread: true,
  });
  view.unmount();
  restart();
  renderWithProviders(<App />, { ipc: { ...app.ipc, threadOpen: async (threadId) => makeSnapshot({
    threadId, items: items.filter((item) => item.id !== "item-2"),
  }) } });
  expect((await screen.findByTestId("timeline-scroller")).scrollTop).toBe(180);
  expect(useAppStore.getState().toast?.message).toContain("nearest available position");
  expect(screen.getByRole("button", { name: "New messages" })).toBeVisible();
  expect(useAppStore.getState().back).toHaveLength(0);
});

it("waits for the latest persisted navigation before idle quit", async () => {
  const slow = gate();
  const app = setup({
    settingsUpdate: vi.fn(async (update) => {
      if (update.lastThreadId === "project") await slow.wait;
      return { ...sampleSettings, ...update };
    }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  fireEvent.click(screen.getByText("Travel"));
  await act(async () => app.quit());
  expect(app.ipc.appConfirmQuit).not.toHaveBeenCalled();
  await act(async () => slow.release());
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.ipc.settingsUpdate).toHaveBeenLastCalledWith({ clearLastProject: true, lastThreadId: "solo" });
});

it("does not acknowledge or automatically retry an uncertain delivery on navigation", async () => {
  const app = setup({
    threadSubmitDraft: vi.fn(async () => { throw { code: "thread.delivery_uncertain", message: "Unknown" }; }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "Check history first" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(await screen.findByRole("alert")).toHaveTextContent("Delivery is uncertain");
  fireEvent.click(screen.getByText("Travel"));
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(await screen.findByDisplayValue("Check history first")).toBeVisible();
  expect(app.ipc.threadSubmitDraft).toHaveBeenCalledOnce();
  expect(app.ipc.draftsSave).toHaveBeenCalledOnce();
  expect(app.ipc.draftsClear).not.toHaveBeenCalled();
});
