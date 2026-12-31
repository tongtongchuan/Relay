import { togglePlan } from "../test/commands";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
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
    draftsClear: vi.fn<RelayIpc["draftsClear"]>(async (target) => { drafts.delete(targetKey(target)); }),
    draftsListTargets: async () => Array.from(drafts.values(), (draft) => draft.target),
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, input) => {
      const saved = { target, input, revision: ++revision, updatedAt: revision };
      drafts.set(targetKey(target), saved);
      return saved;
    }),
    readingSave: vi.fn<RelayIpc["readingSave"]>(async (id, reading) => { readings.set(id, reading); }),
    ...overrides,
  });
  return { ipc, drafts, readings, publish: (event: CoreEvent) => publish(event), hide: () => hide(), quit: () => quit(false),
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

async function openWithLateSessionDraft(withImage = false) {
  const app = setup();
  const stored = await app.ipc.draftsSave(project, {
    text: "Unseen report", selection: { anchor: 6, focus: 1 },
    attachments: withImage ? [{ id: "old", name: "old.png", path: "old.png", mimeType: "image/png" }] : [],
  });
  const reading = gate();
  const get = vi.fn<RelayIpc["draftsGet"]>(async (target) => {
    const row = await app.ipc.draftsGet(target);
    if (targetKey(target) === targetKey(project)) await reading.wait;
    return row;
  });
  // vi.fn(existingMock) returns the same mock. Keep failure injection separate from storage.
  const hold = vi.fn<RelayIpc["draftsHold"]>((target, revision) => app.ipc.draftsHold(target, revision));
  const view = renderWithProviders(<App />, { ipc: { ...app.ipc, draftsGet: get, draftsHold: hold } });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor() as HTMLTextAreaElement;
  expect(get).toHaveBeenCalledWith(project);
  expect(editor).toHaveValue("");
  return { app, stored, reading, hold, view, editor };
}

it("restores a late session draft when the user erases only their temporary text", async () => {
  const { app, stored, reading, view, editor } = await openWithLateSessionDraft();
  fireEvent.change(editor, { target: { value: "temporary" } });
  fireEvent.change(editor, { target: { value: "" } });
  await act(async () => reading.release());
  await waitFor(() => expect(editor).toHaveValue(stored.input.text));
  expect(editor.selectionStart).toBe(1);
  expect(editor.selectionEnd).toBe(6);
  expect(editor.selectionDirection).toBe("backward");
  fireEvent.click(screen.getByText("Travel"));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.ipc.draftsClear).not.toHaveBeenCalled();
  expect(app.drafts.get(targetKey(project))).toEqual(stored);
  expect(await app.ipc.draftsHeld(project)).toEqual([]);
  view.unmount();
  restart();
  renderWithProviders(<App />, { ipc: { ...app.ipc } });
  expect(await screen.findByDisplayValue(stored.input.text)).toBeVisible();
});

it.each([false, true])("keeps a late session draft recoverable apart from a new edit (images: %s)", async (images) => {
  const { app, stored, reading, view, editor } = await openWithLateSessionDraft(images);
  fireEvent.change(editor, { target: { value: "New request" } });
  editor.focus();
  editor.setSelectionRange(2, 5);
  fireEvent.select(editor);
  if (images) {
    pasteImages(editor, "new.png");
    await waitFor(() => expect(app.ipc.attachmentSave).toHaveBeenCalledOnce());
  }
  expect(app.drafts.get(targetKey(project))).toEqual(stored);
  await act(async () => reading.release());
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.drafts.get(targetKey(project))?.input).toMatchObject({
    text: "New request", selection: { anchor: 2, focus: 5 },
    attachments: images ? [{ name: "new.png" }] : [],
  });
  expect(await app.ipc.draftsHeld(project)).toEqual([stored]);
  view.unmount();
  restart();
  renderWithProviders(<App />, { ipc: { ...app.ipc } });
  const current = await screen.findByDisplayValue("New request") as HTMLTextAreaElement;
  const restore = await screen.findByRole("button", { name: "Restore draft" });
  expect(restore).toBeDisabled();
  expect(screen.getByText(stored.input.text)).toBeVisible();
  expect(current.selectionStart).toBe(2);
  expect(current.selectionEnd).toBe(5);
  if (images) {
    expect(screen.getByText("old.png")).toBeVisible();
    expect(screen.getByText("new.png")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Remove attachment" }));
    expect(screen.queryByText("new.png")).toBeNull();
  }
  fireEvent.change(current, { target: { value: "" } });
  await waitFor(() => expect(restore).toBeEnabled());
  fireEvent.click(restore);
  await waitFor(() => expect(current).toHaveValue(stored.input.text));
  await waitFor(() => expect(screen.queryByRole("button", { name: "Restore draft" })).toBeNull());
  expect(app.drafts.get(targetKey(project))?.input).toEqual(stored.input);
  expect(current.selectionDirection).toBe("backward");
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("appends a pending paste to a late session draft after an erased edit during read recovery", async () => {
  const first = gate();
  const retry = gate();
  const app = setup();
  const old = { id: "old", name: "old.png", path: "old.png", mimeType: "image/png" };
  const stored = await app.ipc.draftsSave(project, {
    text: "Unseen report", attachments: [old], selection: { anchor: 6, focus: 1 },
  });
  const get = vi.fn<RelayIpc["draftsGet"]>()
    .mockImplementationOnce(async () => { await first.wait; throw new Error("Read failed"); })
    .mockImplementation(async (target) => { await retry.wait; return app.ipc.draftsGet(target); });
  // Startup also reads the new-project draft before opening this saved session.
  const draftsGet: RelayIpc["draftsGet"] = (target) =>
    targetKey(target) === targetKey(project) ? get(target) : app.ipc.draftsGet(target);
  renderWithProviders(<App />, { ipc: { ...app.ipc, draftsGet } });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor() as HTMLTextAreaElement;
  expect(get).toHaveBeenNthCalledWith(1, project);
  pasteImages(editor, "new.png");
  await waitFor(() => expect(app.ipc.attachmentSave).toHaveBeenCalledOnce());
  await act(async () => first.release());
  expect(await screen.findByRole("alert")).toHaveTextContent("Read failed");
  fireEvent.change(editor, { target: { value: "temporary" } });
  await waitFor(() => expect(get).toHaveBeenCalledTimes(2));
  expect(get).toHaveBeenNthCalledWith(2, project);
  fireEvent.change(editor, { target: { value: "" } });
  await act(async () => retry.release());
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.drafts.get(targetKey(project))?.input).toMatchObject({
    ...stored.input, attachments: [old, { name: "new.png" }],
  });
  expect(editor).toHaveValue(stored.input.text);
  expect(editor.selectionDirection).toBe("backward");
  expect(app.ipc.draftsClear).not.toHaveBeenCalled();
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("blocks overwrite, delivery and quit until the late session draft is safely held", async () => {
  const { app, stored, reading, hold, editor } = await openWithLateSessionDraft();
  hold.mockRejectedValue(new Error("Storage unavailable"));
  fireEvent.change(editor, { target: { value: "New request" } });
  await act(async () => reading.release());
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(hold).toHaveBeenCalledWith(project, stored.revision));
  await act(async () => app.quit());
  expect(app.ipc.appConfirmQuit).not.toHaveBeenCalled();
  expect(app.drafts.get(targetKey(project))).toEqual(stored);
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(editor).toHaveValue("New request");
  expect(app.ipc.draftsHold).not.toHaveBeenCalled();
  hold.mockImplementation(app.ipc.draftsHold);
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.ipc.draftsHold).toHaveBeenCalledExactlyOnceWith(project, stored.revision);
  expect(await app.ipc.draftsHeld(project)).toEqual([stored]);
  expect(app.drafts.get(targetKey(project))?.input.text).toBe("New request");
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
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

async function startWithLostReply({
  pendingReply, firstRead, retryRead, image, settings = sampleSettings,
}: {
  pendingReply?: ReturnType<typeof gate>;
  firstRead?: ReturnType<typeof gate>;
  retryRead?: ReturnType<typeof gate>;
  image?: string;
  settings?: typeof sampleSettings;
}) {
  useAppStore.getState().setSettings(settings);
  const accepted = new Set<string>();
  const receiptReads = vi.fn();
  const receiptResults = vi.fn();
  let saved: Draft | null = null;
  let revision = 0;
  const app = setup({
    projectsList: async () => [],
    draftsGet: async () => {
      if (accepted.size === 1) {
        receiptReads(saved);
        if (firstRead && receiptReads.mock.calls.length === 1) await firstRead.wait;
        if (retryRead && receiptReads.mock.calls.length === 1) throw new Error("Receipt unavailable");
        if (retryRead) await retryRead.wait;
        receiptResults(saved);
      }
      return saved;
    },
    draftsClear: vi.fn(async () => { saved = null; }),
    draftsSave: async (target, input) => {
      // Match Store::save_draft for an already accepted independent submission.
      if (input.submissionId && accepted.has(input.submissionId)) {
        throw { code: "thread.already_sent", message: "The first message has already been sent" };
      }
      saved = { target, input, revision: ++revision, updatedAt: revision };
      return saved;
    },
    threadStart: vi.fn<RelayIpc["threadStart"]>(async (_, input, submitted) => {
      const id = input.submissionId!;
      if (accepted.has(id)) return makeSnapshot({ threadId: "solo", projectId: null });
      if (saved?.revision !== submitted || saved.input.submissionId !== id) throw new Error("Stale draft");
      accepted.add(id);
      saved = null;
      if (accepted.size === 1) {
        if (pendingReply) await pendingReply.wait;
        throw new Error("Reply lost");
      }
      return makeSnapshot({ threadId: "second", projectId: null });
    }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  const editor = await findEditor() as HTMLTextAreaElement;
  fireEvent.change(editor, { target: { value: "notes" } });
  if (image) {
    pasteImages(editor, image);
    expect(await screen.findByText(image)).toBeVisible();
    await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeEnabled());
  }
  fireEvent.keyDown(editor, { key: "Enter" });
  return { editor, app, accepted, receiptReads, receiptResults };
}

async function loseIndependentReply(retryRead?: ReturnType<typeof gate>, image?: string) {
  const result = await startWithLostReply({ retryRead, image });
  await screen.findByText("Reply lost");
  return result;
}

it("keeps explicit Read only when editing during the retry of a failed receipt read", async () => {
  const retryRead = gate();
  const { editor, app, accepted, receiptReads } = await startWithLostReply({
    retryRead, settings: { ...sampleSettings, defaultApprovalPreset: "fullAccess" },
  });
  await screen.findByText("Reply lost");
  await waitFor(() => expect(receiptReads).toHaveBeenCalledTimes(2));
  fireEvent.click(screen.getByRole("button", { name: "Approval, Full access" }));
  fireEvent.click(await screen.findByRole("menuitemradio", { name: "Read only" }));
  expect(screen.getByRole("button", { name: "Approval, Read only" })).toBeVisible();
  fireEvent.change(editor, { target: { value: "Revised notes" } });
  await act(async () => retryRead.release());
  await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeEnabled());
  const displayed = screen.getByRole("button", { name: /^Approval, / }).getAttribute("aria-label");
  expect(useAppStore.getState().settings?.defaultApprovalPreset).toBe("fullAccess");
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, edited] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(edited[1].options?.approvalPreset).toBe("readOnly");
  expect(displayed).toBe("Approval, Read only");
  expect(edited[1].text).toBe("Revised notes");
  expect(edited[1].submissionId).toBeTruthy();
  expect(edited[1].submissionId).not.toBe(first[1].submissionId);
  expect(edited[2]).not.toBe(first[2]);
  expect(accepted).toEqual(new Set([first[1].submissionId, edited[1].submissionId]));
});

it.each([
  { title: "reuses a lost reply when editing and undoing during the first receipt read", duringRead: true },
  { title: "reuses the receipt when undoing an edit before the first threadStart rejects", duringRead: false },
])("$title", async ({ duringRead }) => {
  const pause = gate();
  const { editor, app, accepted, receiptReads } = await startWithLostReply(
    duringRead ? { firstRead: pause } : { pendingReply: pause },
  );
  await waitFor(() => expect(accepted.size).toBe(1));
  if (duringRead) await waitFor(() => expect(receiptReads).toHaveBeenCalledOnce());
  else expect(receiptReads).not.toHaveBeenCalled();
  expect(accepted.size).toBe(1);
  expect(screen.queryByText("Reply lost")).toBeNull();
  fireEvent.change(editor, { target: { value: "notes!" } });
  expect(editor).toHaveValue("notes!");
  fireEvent.change(editor, { target: { value: "notes" } });
  await act(async () => pause.release());
  expect(await screen.findByText("Reply lost")).toBeVisible();
  expect(editor).toHaveValue("notes");
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(accepted.size).toBe(1);
  expect(retry[1].text).toBe(first[1].text);
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
});

it("reuses an undone first message after a delayed receipt read fails and a refresh finds no draft", async () => {
  const firstRead = gate();
  const retryRead = gate();
  const { editor, app, accepted, receiptReads, receiptResults } =
    await startWithLostReply({ firstRead, retryRead });
  await waitFor(() => expect(receiptReads).toHaveBeenCalledExactlyOnceWith(null));
  const visit = useAppStore.getState().destination;
  expect(accepted.size).toBe(1);
  expect(screen.queryByText("Reply lost")).toBeNull();
  fireEvent.change(editor, { target: { value: "notes!" } });
  expect(editor).toHaveValue("notes!");
  fireEvent.change(editor, { target: { value: "notes" } });
  await act(async () => firstRead.release());
  expect(await screen.findByText("Reply lost")).toBeVisible();
  await waitFor(() => expect(receiptReads).toHaveBeenNthCalledWith(2, null));
  expect(receiptResults).not.toHaveBeenCalled();
  await act(async () => retryRead.release());
  expect(receiptResults).toHaveBeenCalledExactlyOnceWith(null);
  expect(useAppStore.getState().destination).toBe(visit);
  expect(editor).toHaveValue("notes");
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(accepted.size).toBe(1);
  expect(retry[1].text).toBe(first[1].text);
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
});

it.each(["immediately", "after flushing"])("submits edited text once %s after a lost reply", async (timing) => {
  const { editor, app, accepted } = await loseIndependentReply();
  fireEvent.change(editor, { target: { value: "Revised notes" } });
  if (timing === "after flushing") await act(async () => app.hide());
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(accepted.size).toBe(2));
  expect(app.ipc.threadStart).toHaveBeenCalledTimes(2);
  const [first, edited] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(first[1].text).toBe("notes");
  expect(edited[1].text).toBe("Revised notes");
  expect(first[1].submissionId).toBeTruthy();
  expect(edited[1].submissionId).toBeTruthy();
  expect(edited[1].submissionId).not.toBe(first[1].submissionId);
  expect(edited[2]).not.toBe(first[2]);
  expect(accepted).toEqual(new Set([first[1].submissionId, edited[1].submissionId]));
});

it("reuses the receipt when an edit is undone before Enter after a lost reply", async () => {
  const { editor, app, accepted } = await loseIndependentReply();
  fireEvent.change(editor, { target: { value: "notes!" } });
  fireEvent.change(editor, { target: { value: "notes" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(retry[1].text).toBe(first[1].text);
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
  expect(accepted.size).toBe(1);
});

it.each(["", "notes!"])("reuses the receipt after flushing %j and undoing it after a lost reply", async (edit) => {
  const { editor, app, accepted } = await loseIndependentReply();
  const target = { kind: "newIndependent" } as const;
  fireEvent.change(editor, { target: { value: edit } });
  await act(async () => app.hide());
  const pending = await app.ipc.draftsGet(target);
  if (edit) expect(pending?.input.text).toBe(edit);
  else expect(pending).toBeNull();
  fireEvent.change(editor, { target: { value: "notes" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
  expect(accepted.size).toBe(1);
  await act(async () => app.quit());
  expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce();
  expect(await app.ipc.draftsGet(target)).toBeNull();
});

it.each([false, true])("recovers a failed receipt read after a lost reply (edited: %s)", async (edited) => {
  const retryRead = gate();
  const { editor, app, accepted } = await loseIndependentReply(retryRead);
  editor.focus();
  editor.setSelectionRange(1, 1);
  fireEvent.select(editor);
  if (edited) fireEvent.change(editor, { target: { value: "Changed during recovery" } });
  await act(async () => retryRead.release());
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  if (!edited) await act(async () => app.hide());
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(accepted.size).toBe(edited ? 2 : 1);
  expect(retry[1].text).toBe(edited ? "Changed during recovery" : "notes");
  if (edited) {
    expect(retry[1].submissionId).toBeTruthy();
    expect(retry[1].submissionId).not.toBe(first[1].submissionId);
    expect(retry[2]).not.toBe(first[2]);
  } else {
    expect(retry[1].submissionId).toBe(first[1].submissionId);
    expect(retry[2]).toBe(first[2]);
  }
});

it("keeps a removed attachment out of the retry after a failed receipt read", async () => {
  const retryRead = gate();
  const { editor, app, accepted } = await loseIndependentReply(retryRead, "chart.png");
  fireEvent.click(screen.getByRole("button", { name: "Remove attachment" }));
  expect(screen.queryByText("chart.png")).toBeNull();
  await act(async () => retryRead.release());
  await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeEnabled());
  expect(screen.queryByText("chart.png")).toBeNull();
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(accepted.size).toBe(2));
  expect(app.ipc.threadStart).toHaveBeenCalledTimes(2);
  const [first, edited] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(first[1].attachments).toMatchObject([{ name: "chart.png" }]);
  expect(edited[1].text).toBe(first[1].text);
  expect(edited[1].attachments).toEqual([]);
  expect(edited[1].submissionId).toBeTruthy();
  expect(edited[1].submissionId).not.toBe(first[1].submissionId);
  expect(edited[2]).not.toBe(first[2]);
});

function clickNewIndependentThread() {
  const sidebar = within(screen.getByRole("complementary"));
  // The inline Draft badge can be adjacent to the button text in the accessible name.
  const newThread = sidebar.getByRole("button", { name: /^New thread(?: ?Draft)?$/ });
  expect(newThread).toBeVisible();
  expect(newThread).toBeEnabled();
  expect(sidebar.getByText("New thread", { selector: "button" })).toBe(newThread);
  fireEvent.click(newThread);
}

it("starts a fresh same-text submission when New thread is clicked without leaving", async () => {
  const { editor, app, accepted } = await loseIndependentReply();
  const visit = useAppStore.getState().navigationRevision;
  clickNewIndependentThread();
  expect(useAppStore.getState().navigationRevision).toBeGreaterThan(visit);
  expect(useAppStore.getState().destination).toEqual({ kind: "newIndependent" });
  expect(await findEditor()).toBe(editor);
  expect(editor).toHaveValue("notes");
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, next] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(accepted.size).toBe(2);
  expect(next[0]).toEqual({ kind: "newIndependent" });
  expect(next[1].text).toBe(first[1].text);
  expect(next[1].submissionId).toBeTruthy();
  expect(next[1].submissionId).not.toBe(first[1].submissionId);
  expect(next[2]).not.toBe(first[2]);
});

async function submitSameTextInNewThread(app: ReturnType<typeof setup>, accepted: Set<string>) {
  // Keep the same IPC and workspace. A fresh IPC would also discard the editor cache.
  const calls = vi.mocked(app.ipc.threadStart).mock.calls;
  const before = calls.length;
  expect(accepted.size).toBe(1);
  clickNewIndependentThread();
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBeNull());
  expect(useAppStore.getState().destination).toEqual({ kind: "newIndependent" });
  const fresh = await findEditor();
  expect(fresh).toHaveValue("");
  fireEvent.change(fresh, { target: { value: "notes" } });
  fireEvent.keyDown(fresh, { key: "Enter" });
  await waitFor(() => expect(accepted.size).toBe(2));
  expect(calls).toHaveLength(before + 1);
  const [target, message, revision] = calls[before];
  expect(target).toEqual({ kind: "newIndependent" });
  expect(message.text).toBe(calls[0][1].text);
  expect(message.submissionId).toBeTruthy();
  expect(message.submissionId).not.toBe(calls[0][1].submissionId);
  expect(revision).not.toBe(calls[0][2]);
}

it("treats identical text as a new submission after reopening the accepted conversation", async () => {
  const { editor, app, accepted } = await loseIndependentReply();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  expect(app.ipc.threadStart).toHaveBeenCalledTimes(2);
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
  await submitSameTextInNewThread(app, accepted);
});

it("treats identical text as a new submission after clearing the editor and leaving", async () => {
  const { editor, app, accepted } = await loseIndependentReply();
  fireEvent.change(editor, { target: { value: "" } });
  await act(async () => app.hide());
  expect(await app.ipc.draftsGet({ kind: "newIndependent" })).toBeNull();
  fireEvent.click(await screen.findByText("Travel"));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  await submitSameTextInNewThread(app, accepted);
});

it("starts a fresh same-text message via New thread after leaving a lost reply", async () => {
  const { app, accepted } = await loseIndependentReply();
  fireEvent.click(await screen.findByText("Travel"));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  await submitSameTextInNewThread(app, accepted);
});

it.each([
  { title: "reuses a lost reply via Back to the original visit", failedRead: false },
  { title: "recovers the original receipt via Back after the first receipt read fails", failedRead: true },
])("$title", async ({ failedRead }) => {
  const retryRead = failedRead ? gate() : undefined;
  const { app, accepted } = await loseIndependentReply(retryRead);
  if (retryRead) await act(async () => retryRead.release());
  fireEvent.click(await screen.findByText("Travel"));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  fireEvent.click(screen.getByRole("button", { name: "Back" }));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBeNull());
  const returned = await findEditor();
  fireEvent.change(returned, { target: { value: "notes" } });
  if (retryRead) await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeEnabled());
  expect(app.ipc.threadStart).toHaveBeenCalledOnce();
  fireEvent.keyDown(returned, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(retry[1].text).toBe(first[1].text);
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
  expect(accepted.size).toBe(1);
});

it("reuses the independent receipt if only the caret moved after a lost reply", async () => {
  const { editor, app, accepted } = await loseIndependentReply();
  editor.focus();
  editor.setSelectionRange(1, 1);
  fireEvent.select(editor);
  await act(async () => app.hide());
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  expect(accepted.size).toBe(1);
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
});

it("offers the rejected message for recovery without replacing a newer saved draft", async () => {
  const ack = gate();
  const app = setup({
    threadSubmitDraft: vi.fn<RelayIpc["threadSubmitDraft"]>(async () => {
      await ack.wait;
      throw new Error("Send rejected");
    }),
  });
  const view = renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "Original request" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadSubmitDraft).toHaveBeenCalledOnce());
  expect(app.drafts.get(targetKey(project))?.input.text).toBe("Original request");
  fireEvent.change(editor, { target: { value: "Next message" } });
  fireEvent.blur(editor);
  await waitFor(() => expect(app.drafts.get(targetKey(project))?.input.text).toBe("Next message"));
  await act(async () => ack.release());
  expect(await screen.findByText("Send rejected")).toBeVisible();
  expect(editor).toHaveValue("Next message");
  expect(await screen.findByText("Original request")).toBeVisible();
  expect(screen.getByRole("button", { name: "Restore draft" })).toBeDisabled();
  view.unmount();
  restart();
  renderWithProviders(<App />, { ipc: { ...app.ipc } });
  const restored = await screen.findByDisplayValue("Next message");
  const restore = await screen.findByRole("button", { name: "Restore draft" });
  expect(restore).toBeDisabled();
  fireEvent.change(restored, { target: { value: "" } });
  fireEvent.click(restore);
  await waitFor(() => expect(restored).toHaveValue("Original request"));
  await waitFor(() => expect(screen.queryByRole("button", { name: "Restore draft" })).toBeNull());
  expect(app.drafts.get(targetKey(project))?.input.text).toBe("Original request");
  expect(app.ipc.threadSubmitDraft).toHaveBeenCalledOnce();
});

it("keeps an unfinished answer when the current sidebar row is selected again", async () => {
  const app = setup({
    threadOpen: async (threadId) => makeSnapshot({
      threadId, items, status: "waitingInput", activeTurnId: "turn-9",
      pendingRequests: [{
        requestId: "req-input", createdAt: 11,
        kind: {
          type: "userInput", itemId: "item-9", turnId: "turn-9", isBlocking: true,
          questions: [{
            id: "q2", header: "Notes", question: "Anything else?", options: [], isOther: true, isSecret: false,
          }],
        },
      }],
    }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  const answer = await screen.findByRole("textbox", { name: "Anything else?" }, { timeout: 4000 });
  fireEvent.change(answer, { target: { value: "Keep this response" } });
  expect(answer).toHaveValue("Keep this response");
  fireEvent.click(screen.getByText("Budget"));
  expect(screen.getByRole("textbox", { name: "Anything else?" })).toHaveValue("Keep this response");
  act(() => useAppStore.getState().navigate({
    kind: "session", projectId: 1, threadId: "project", jump: { turnId: "turn-3", itemId: "item-3" },
  }));
  expect(screen.getByTestId("timeline-item-item-3")).toHaveAttribute("data-highlighted");
  expect(answer).toBeInTheDocument();
  expect(answer).toHaveValue("Keep this response");
});

it("retains ordinary answers per thread and request, forgetting secrets, submitted and expired forms", async () => {
  const app = setup({
    threadOpen: async (threadId) => makeSnapshot({
      threadId, status: "waitingInput", activeTurnId: "turn-9", projectId: threadId === "solo" ? null : 1,
      pendingRequests: [
        { requestId: "ask", createdAt: 11, kind: {
          type: "userInput", itemId: "item-9", turnId: "turn-9", isBlocking: true,
          questions: [
            { id: "a", header: "Details", question: "Name?", options: [], isOther: true, isSecret: false },
            { id: "b", header: "Secret", question: "Code?", options: [], isOther: true, isSecret: true },
          ],
        } },
        { requestId: "form", createdAt: 12, kind: {
          type: "mcpElicitation", mode: "form", serverName: "local", message: "Contact", url: null,
          elicitationId: "abc", schemaJson: JSON.stringify({ type: "object", properties: {
            nickname: { type: "string" }, key: { type: "string", writeOnly: true },
          } }),
        } },
      ],
    }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  const answer = await screen.findByLabelText("Name?", {}, { timeout: 4000 });
  fireEvent.change(answer, { target: { value: "Alice" } });
  fireEvent.change(screen.getByLabelText("Code?"), { target: { value: "1234" } });
  fireEvent.change(screen.getByLabelText("nickname"), { target: { value: "Al" } });
  fireEvent.change(screen.getByLabelText("key"), { target: { value: "priv" } });
  fireEvent.click(screen.getByText("Travel"));
  await waitFor(() => expect(answer).not.toBeInTheDocument());
  expect(await screen.findByLabelText("Name?")).toHaveValue("");
  fireEvent.click(screen.getByText("Budget"));
  expect(await screen.findByLabelText("Name?")).toHaveValue("Alice");
  expect(screen.getByLabelText("Code?")).toHaveValue("");
  expect(screen.getByLabelText("nickname")).toHaveValue("Al");
  expect(screen.getByLabelText("key")).toHaveValue("");
  expect(app.ipc.draftsSave).not.toHaveBeenCalled();
  fireEvent.change(screen.getByLabelText("Code?"), { target: { value: "456" } });
  fireEvent.click(screen.getByRole("button", { name: "Send answer" }));
  await screen.findByText("Response sent");
  fireEvent.click(screen.getByText("Travel"));
  const store = useThreadStore.getState();
  const snapshot = store.threads.project.snapshot;
  act(() => {
    store.upsertSnapshot({ ...snapshot, seq: 2, pendingRequests: [snapshot.pendingRequests[0]] });
    store.upsertSnapshot({ ...snapshot, seq: 3 });
  });
  fireEvent.click(screen.getByText("Budget"));
  expect(await screen.findByLabelText("Name?")).toHaveValue("");
  expect(screen.getByLabelText("nickname")).toHaveValue("");
});

it("ignores mouse Back during IME composition", async () => {
  const app = setup();
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  fireEvent.click(screen.getByText("Travel"));
  const editor = await findEditor();
  editor.focus();
  fireEvent.compositionStart(editor);
  fireEvent.mouseDown(editor, { button: 3 });
  expect(useAppStore.getState().activeThreadId).toBe("solo");
  fireEvent.compositionEnd(editor);
  fireEvent.mouseDown(editor, { button: 3 });
  expect(useAppStore.getState().activeThreadId).toBe("project");
});

it("places the divider at the first unread reply when two turns finish before the first read", async () => {
  layout();
  vi.spyOn(document, "hasFocus").mockReturnValue(false);
  const question: TimelineItem = {
    id: "q1", turnId: "1", createdAt: 1, kind: { type: "userMessage", text: "First request", attachments: [] },
  };
  const app = setup({
    threadOpen: async (threadId) => threadId === "project"
      ? makeSnapshot({ threadId, status: "running", activeTurnId: "1", items: [question] })
      : makeSnapshot({ threadId, projectId: null, items }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByTestId("timeline-item-q1", {}, { timeout: 4000 });
  fireEvent.click(screen.getByText("Travel"));
  await screen.findByText("Message 1");
  const first = [question, { ...items[0], turnId: "1", id: "a1" }];
  const both = [...first, { ...question, id: "q2", turnId: "2" }, { ...items[1], turnId: "2", id: "a2" }];
  const { upsertSnapshot } = useThreadStore.getState();
  const seq = useThreadStore.getState().threads.project.snapshot.seq;
  act(() => {
    app.publish({ type: "thread", threadId: "project", seq: seq + 1,
      event: { type: "timelineItemUpsert", item: first[1] } });
    app.publish({ type: "thread", threadId: "project", seq: seq + 2,
      event: { type: "statusChanged", status: "idle", activeTurnId: null, error: null } });
  });
  act(() => upsertSnapshot(makeSnapshot({ threadId: "project", seq: seq + 3, items: both })));
  act(() => app.publish({ type: "notification", notification: {
    kind: "queueCompleted", threadId: "project", title: "Done", body: "Done", requestId: null,
  } }));
  fireEvent.click(screen.getByText("Budget"));
  expect(await screen.findByTestId("timeline-item-a1")).toHaveTextContent("Unread messages");
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.readings.get("project")?.firstUnread).toEqual({ turnId: "1", itemId: "a1" });
});

it("retries a failed manual unread write before confirming idle quit", async () => {
  const app = setup();
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  vi.mocked(app.ipc.readingSave).mockRejectedValueOnce(new Error("Transient database error"));
  fireEvent.contextMenu(screen.getByText("Budget"));
  fireEvent.click(screen.getByText("Mark as unread"));
  await waitFor(() => expect(app.ipc.readingSave).toHaveBeenCalled());
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.readings.get("project")?.manualUnread).toBe(true);
});

it("marks a background reply unread when a resync recovers the missing completion", async () => {
  let receive!: (event: CoreEvent) => void;
  const app = setup({
    subscribe: async (handler) => { receive = handler; return () => undefined; },
    threadOpen: async (threadId) => threadId === "project"
      ? makeSnapshot({ threadId, items: items.slice(0, 7), status: "running", activeTurnId: "turn-7" })
      : makeSnapshot({ threadId, projectId: null, items }),
    threadResync: async (threadId) => makeSnapshot({ threadId, seq: 6, items: items.slice(0, 8) }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  fireEvent.click(screen.getByText("Travel"));
  expect(useAppStore.getState().activeThreadId).toBe("solo");
  await act(async () => receive({
    type: "thread", threadId: "project", seq: 5, event: { type: "titleChanged", title: "After gap" },
  }));
  expect(useThreadStore.getState().threads.project.snapshot.seq).toBe(6);
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
});

it("blocks quit on a persistent reading failure and retries the latest state on the next quit", async () => {
  const app = setup();
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const save = vi.mocked(app.ipc.readingSave);
  const failure = new Error("Storage unavailable");
  save.mockRejectedValueOnce(failure).mockRejectedValueOnce(failure);
  fireEvent.contextMenu(screen.getByText("Budget"));
  fireEvent.click(screen.getByText("Mark as unread"));
  await act(async () => app.quit());
  expect(save).toHaveBeenCalledTimes(2);
  expect(useAppStore.getState().toast?.message).toContain("Could not save the reading position");
  expect(app.ipc.appConfirmQuit).not.toHaveBeenCalled();
  await act(async () => app.quit());
  expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce();
  expect(app.readings.get("project")?.manualUnread).toBe(true);
});

it("does not mark initial or unchanged history snapshots unread", async () => {
  let emit!: (event: CoreEvent) => void;
  const app = setup({
    subscribe: async (handler) => { emit = handler; return () => undefined; },
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const threadId = "solo";
  for (const seq of [1, 2]) {
    act(() => emit({ type: "thread", threadId, seq, event: {
      type: "snapshot", snapshot: makeSnapshot({ threadId, projectId: null, seq, items }),
    } }));
  }
  expect(useAppStore.getState().unreadThreads.solo).toBeFalsy();
  act(() => emit({ type: "thread", threadId, seq: 3, event: {
    type: "statusChanged", status: "running", activeTurnId: "turn-9", error: null,
  } }));
  act(() => emit({ type: "thread", threadId, seq: 5, event: {
    type: "snapshot", snapshot: makeSnapshot({ threadId, projectId: null, seq: 5, items }),
  } }));
  expect(useAppStore.getState().unreadThreads.solo).toBe(true);
});

it("retains an unsent message when its initial save fails during a second edit", async () => {
  const saving = gate();
  const app = setup();
  vi.mocked(app.ipc.draftsSave).mockImplementationOnce(async () => {
    await saving.wait;
    throw new Error("Transient database error");
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "First request" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.draftsSave).toHaveBeenCalledTimes(1));
  fireEvent.change(editor, { target: { value: "Second request" } });
  fireEvent.blur(editor);
  await act(async () => saving.release());
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(app.drafts.get(targetKey(project))?.input.text).toBe("Second request");
  expect(await app.ipc.draftsHeld(project)).toMatchObject([{ input: { text: "First request" } }]);
});

it("leaves the saved draft intact when queue recovery is clicked before it loads", async () => {
  const loading = gate();
  const stored = {
    text: "New draft",
    attachments: [{ id: "new", name: "new.png", path: "/tmp/new.png", mimeType: null }],
  };
  const app = setup({
    draftsGet: async (target) => {
      if (target.kind !== "session") return null;
      await loading.wait;
      return { target, revision: 4, updatedAt: 4, input: stored };
    },
    threadOpen: async (threadId) => makeSnapshot({ threadId, items, queue: [{
      id: 7, threadId, text: "Queued message", createdAt: 1, orderIndex: 1,
      attachments: [{ id: "old", name: "old.png", path: "/tmp/old.png", mimeType: null }],
      deliveryUncertain: true,
    }] }),
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  const copy = await screen.findByRole("button", { name: "Delivery unknown" }, { timeout: 4000 });
  expect(copy).toBeDisabled();
  fireEvent.click(copy);
  await act(async () => loading.release());
  act(app.quit);
  await waitFor(() => expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce());
  const editor = await findEditor();
  expect(copy).toBeDisabled();
  expect(app.ipc.draftsSave).not.toHaveBeenCalled();
  expect(app.drafts.get(targetKey(project))?.input ?? stored).toEqual(stored);
  expect(editor).toHaveValue(stored.text);
  expect(screen.getByText("new.png")).toBeVisible();
});

it("lets Relay quit after an option change on an already delivered first message", async () => {
  const { app, accepted } = await loseIndependentReply();
  togglePlan();
  expect(screen.queryByText("Plan mode")).toBeVisible();
  await act(async () => app.quit());
  expect(accepted.size).toBe(1);
  expect(app.ipc.appConfirmQuit).toHaveBeenCalledWith(false);
});

it("marks a reply unread when manual refresh returns before its duplicate snapshot event", async () => {
  layout();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const refresh = gate();
  let emit!: (event: CoreEvent) => void;
  const snapshot = makeSnapshot({ threadId: "project", seq: 6, items });
  const app = setup({
    subscribe: async (handler) => { emit = handler; return () => undefined; },
    threadOpen: async (threadId) => threadId === "project" ? makeSnapshot({
      threadId, items: items.slice(0, 9), status: "running", activeTurnId: "turn-9", lastError: "Could not resync",
    }) : makeSnapshot({ threadId, projectId: null, items }),
    threadResync: async () => {
      await refresh.wait;
      return snapshot;
    },
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Refresh history" }, { timeout: 4000 }));
  fireEvent.click(screen.getByText("Travel"));
  expect(useAppStore.getState().activeThreadId).toBe("solo");
  await act(async () => refresh.release());
  expect(useThreadStore.getState().threads.project.snapshot.seq).toBe(6);
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
  act(() => emit({ type: "thread", threadId: "project", seq: 6, event: { type: "snapshot", snapshot } }));
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
});

it("keeps new replies unread if the user leaves before a sequence gap is repaired", async () => {
  layout();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const reload = gate();
  let receive!: (event: CoreEvent) => void;
  const app = setup({
    subscribe: async (handler) => { receive = handler; return () => undefined; },
    threadOpen: async (threadId) => makeSnapshot({ threadId, seq: 1, items: items.slice(0, 7) }),
    threadResync: async (threadId) => {
      await reload.wait;
      return makeSnapshot({ threadId, seq: 6, items: items.slice(0, 8) });
    },
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 6", {}, { timeout: 4000 });
  act(() => receive({ type: "thread", threadId: "project", seq: 5,
    event: { type: "statusChanged", activeTurnId: null, status: "idle", error: null },
  }));
  act(() => receive({ type: "notification", notification: {
    kind: "turnCompleted", threadId: "project", title: "Done", body: "Done", requestId: null,
  } }));
  expect(useThreadStore.getState().threads.project.needsResync).toBe(true);
  expect(screen.queryByText("Message 7")).not.toBeInTheDocument();
  fireEvent.focus(window);
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
  expect(useAppStore.getState().readings.project.lastRead?.itemId).toBe("item-6");
  fireEvent.click(screen.getByText("Travel"));
  await act(async () => reload.release());
  expect(useThreadStore.getState().threads.project.snapshot.items).toHaveLength(8);
  expect(useAppStore.getState().readings.project.firstUnread?.itemId).toBe("item-7");
  expect(useAppStore.getState().unreadThreads.project).toBe(true);
});

it("does not move the divider back to an old reply after acknowledging a newer one", async () => {
  layout();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const app = setup();
  app.readings.set("project", {
    ...initialReading, atBottom: false, offset: -25, anchor: { turnId: "turn-2", itemId: "item-2" },
    lastRead: { turnId: "turn-7", itemId: "item-7" }, autoUnread: true,
  });
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Unread messages", {}, { timeout: 4000 });
  fireEvent.contextMenu(screen.getByText("Budget"));
  fireEvent.click(screen.getByText("Mark as read"));
  expect(useAppStore.getState().unreadThreads.project).toBe(false);
  act(() => useThreadStore.getState().upsertSnapshot(makeSnapshot({
    threadId: "project", seq: 2, items: [...items, { ...items[0], id: "new", turnId: "new" }],
  })));
  act(app.complete);
  expect(screen.getByTestId("timeline-item-new")).toHaveTextContent("Unread messages");
  fireEvent.click(screen.getByRole("button", { name: "New messages" }));
  expect(useAppStore.getState().unreadThreads.project).toBe(false);
  expect(screen.getByTestId("timeline-item-item-8")).not.toHaveTextContent("Unread messages");
  expect(screen.getByTestId("timeline-item-new")).toHaveTextContent("Unread messages");
});

it("keeps both messages retryable while storage is unavailable and never retries delivery", async () => {
  const saving = gate();
  const app = setup();
  const save = vi.mocked(app.ipc.draftsSave);
  const failure = new Error("Storage unavailable");
  save.mockImplementationOnce(async () => { await saving.wait; throw failure; })
    .mockRejectedValueOnce(failure)
    .mockRejectedValueOnce(failure);
  renderWithProviders(<App />, { ipc: app.ipc });
  await screen.findByText("Message 1", {}, { timeout: 4000 });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "Unsent" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(save).toHaveBeenCalledOnce());
  fireEvent.change(editor, { target: { value: "Newer" } });
  fireEvent.blur(editor);
  await act(async () => saving.release());
  await act(async () => app.quit());
  expect(app.ipc.appConfirmQuit).not.toHaveBeenCalled();
  expect(editor).toHaveValue("Newer");
  expect(app.drafts.size).toBe(0);
  fireEvent.change(editor, { target: { value: "Newest" } });
  await act(async () => app.quit());
  expect(app.ipc.appConfirmQuit).toHaveBeenCalledOnce();
  expect(await app.ipc.draftsHeld(project)).toMatchObject([{ input: { text: "Unsent" } }]);
  expect(app.drafts.get(targetKey(project))?.input.text).toBe("Newest");
  expect(app.ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

it("uses the same receipt for a retry after changing Plan mode", async () => {
  const { editor, app, accepted } = await loseIndependentReply();
  togglePlan();
  await act(async () => app.hide());
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(app.ipc.threadStart).toHaveBeenCalledTimes(2));
  expect(accepted.size).toBe(1);
  const [first, retry] = vi.mocked(app.ipc.threadStart).mock.calls;
  expect(retry[1].submissionId).toBe(first[1].submissionId);
  expect(retry[2]).toBe(first[2]);
});
