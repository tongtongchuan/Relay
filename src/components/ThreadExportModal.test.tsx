import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useAppStore } from "../stores/appStore";
import { initialReading } from "../stores/reading";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Workspace } from "./Workspace";

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
  useAppStore.getState().selectProject(1);
});

const defaults = { timestamps: false, reasoning: false, tools: false, fileChanges: false };

async function openExport(menu?: string) {
  if (menu) {
    fireEvent.click(await screen.findByRole("button", { name: menu }));
    expect(screen.queryByRole("menuitem", { name: /json|save message|favorite|html|pdf/i })).toBeNull();
    fireEvent.click(screen.getByRole("menuitem", { name: "Export conversation" }));
  } else {
    fireEvent.click(await screen.findByRole("button", { name: "Export conversation" }));
  }
  const dialog = await screen.findByRole("dialog", { name: "Export conversation" });
  expect(within(dialog).queryByRole("combobox")).toBeNull();
  const fields = within(dialog).getAllByRole("checkbox");
  expect(fields).toHaveLength(4);
  fields.forEach((field) => expect(field).not.toBeChecked());
  return within(dialog);
}

it.each([
  ["project", false], ["project", true], ["independent", false], ["independent", true],
] as const)("exports a %s sidebar thread without navigating or marking it read (archived %s)", async (kind, archived) => {
  const reading = { ...initialReading, manualUnread: true, atBottom: false, offset: 17 };
  const session = makeSession({
    ...(kind === "independent" ? { projectId: null, directoryId: 3 } : {}),
    archivedAt: archived ? 100 : null,
    readingState: reading,
  });
  const ipc = createMockIpc({ sessionsList: async (scope) => scope.kind === kind ? [makeSessionSummary({ session })] : [] });
  useAppStore.setState({ unreadThreads: { "thread-1": true }, readings: { "thread-1": reading } });
  const { destination, back, forward, navigationRevision } = useAppStore.getState();
  renderWithProviders(<Workspace />, { ipc });
  if (archived) {
    fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Fix" } });
    fireEvent.click(screen.getByRole("checkbox", { name: /Select Fix/ }));
  }
  const menu = archived ? undefined : "Thread actions";
  const modal = await openExport(menu);
  fireEvent.click(modal.getByRole("button", { name: "Cancel" }));
  expect(ipc.threadExport).not.toHaveBeenCalled();
  if (archived) expect(screen.getByRole("checkbox", { name: /Select Fix/ })).toBeChecked();
  const next = await openExport(menu);
  fireEvent.click(next.getByRole("checkbox", { name: "Visible reasoning" }));
  fireEvent.click(next.getByRole("checkbox", { name: "File changes" }));
  fireEvent.click(next.getByRole("button", { name: "Save Markdown…" }));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "Export conversation" })).toBeNull());
  if (archived) {
    expect(screen.getByRole("searchbox")).toHaveValue("Fix");
    expect(screen.getByRole("checkbox", { name: /Select Fix/ })).toBeChecked();
  }
  expect(ipc.threadExport).toHaveBeenCalledWith("thread-1", { ...defaults, reasoning: true, fileChanges: true });
  expect(useAppStore.getState().toast?.message).toEqual("Conversation saved as Markdown.");
  expect(useAppStore.getState().unreadThreads["thread-1"]).toBe(true);
  expect(useAppStore.getState().activeThreadId).toBeNull();
  expect(useAppStore.getState()).toMatchObject({ destination, back, forward, navigationRevision });
  expect(useAppStore.getState().readings["thread-1"]).toEqual(reading);
  expect(ipc.readingSave).not.toHaveBeenCalled();
  expect(ipc.threadStart).not.toHaveBeenCalled();
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(ipc.threadOpen).not.toHaveBeenCalled();
  expect(ipc.threadReadArchived).not.toHaveBeenCalled();
  expect(ipc.sidebarChange).not.toHaveBeenCalled();
  expect(ipc.threadArchive).not.toHaveBeenCalled();
  expect(ipc.threadUnarchive).not.toHaveBeenCalled();
});

it("exports a running thread from its pin without interrupting or reordering it", async () => {
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project"
      ? [makeSessionSummary({ title: "Pinned work", session: makeSession({ pinOrder: 1 }) })] : [],
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "running", activeTurnId: "turn-1" }));
  renderWithProviders(<Workspace />, { ipc });
  const pins = within(await screen.findByRole("region", { name: "Pinned" }));
  fireEvent.contextMenu(pins.getByText("Pinned work"));
  expect(screen.getByRole("menuitem", { name: /Archive/ })).toBeDisabled();
  fireEvent.click(screen.getByRole("menuitem", { name: "Export conversation" }));
  fireEvent.click(await screen.findByRole("button", { name: "Save Markdown…" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.threadExport).toHaveBeenCalledExactlyOnceWith("thread-1", defaults);
  expect(ipc.threadInterrupt).not.toHaveBeenCalled();
  expect(ipc.sidebarChange).not.toHaveBeenCalled();
});

it.each([false, true])("exports an independent conversation by ID from its header (archived %s)", async (archived) => {
  let notify!: (threadId: string) => void;
  const owner = { threadId: "solo", projectId: null, directoryId: 3 };
  const session = makeSession({ ...owner, archivedAt: archived ? 100 : null });
  const title = "Independent conversation";
  const ipc = createMockIpc({
    subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
    sessionsGet: async () => session,
    sessionsList: async (scope) => scope.kind === "independent" ? [makeSessionSummary({ session, title })] : [],
    threadOpen: vi.fn(async () => makeSnapshot({ ...owner, title })),
  });
  renderWithProviders(<Workspace />, { ipc });
  await waitFor(() => expect(notify).toBeDefined());
  act(() => notify("solo"));
  await waitFor(() => expect(within(screen.getByTestId("thread-header"))
    .getByRole("heading", { name: title })).toBeVisible());
  const modal = await openExport("More thread actions");
  expect(modal.getByText(title)).toBeVisible();
  fireEvent.click(modal.getByRole("button", { name: "Save Markdown…" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.threadExport).toHaveBeenCalledExactlyOnceWith("solo", defaults);
  expect(ipc.threadOpen).toHaveBeenCalledTimes(archived ? 0 : 1);
  expect(ipc.threadUnarchive).not.toHaveBeenCalled();
  expect(useAppStore.getState()).toMatchObject({ activeProjectId: null, activeThreadId: "solo" });
});

it.each([false, true])("exports only the whole thread from its header and handles cancellation and retry (archived %s)", async (archived) => {
  const summary = makeSessionSummary({ title: "Example" });
  summary.session.archivedAt = archived ? 100 : null;
  const items = [
    { id: "u", turnId: "t", createdAt: 0, kind: { type: "userMessage" as const, text: "test", attachments: [] } },
    { id: "a", turnId: "t", createdAt: 1, kind: { type: "assistantMessage" as const, text: "ok" } },
  ];
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [summary] : [],
    threadReadArchived: async () => ({ items, turns: [] }),
    threadOpen: vi.fn(async () => makeSnapshot({ items })),
    threadExport: vi.fn().mockRejectedValueOnce({ code: "thread.history_incomplete", message: "partial" })
      .mockRejectedValueOnce({ code: "io.error", message: "disk" }).mockResolvedValue(false),
  });
  renderWithProviders(<Workspace />, { ipc });
  if (archived) fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
  fireEvent.click(await screen.findByRole("button", { name: /Example/ }));
  for (const id of ["u", "a"]) {
    const row = await screen.findByTestId(`timeline-item-${id}`);
    expect(within(row).queryByRole("button", { name: /export|save|favorite/i })).toBeNull();
  }
  const modal = await openExport("More thread actions");
  const save = modal.getByRole("button", { name: "Save Markdown…" });
  fireEvent.click(save);
  expect(await screen.findByRole("alert")).toHaveTextContent("complete conversation");
  expect(ipc.threadExport).toHaveBeenCalledWith("thread-1", defaults);
  fireEvent.click(save);
  await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("disk space"));
  fireEvent.click(save);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(useAppStore.getState().toast).toBeNull();
  expect(ipc.threadOpen).toHaveBeenCalledTimes(archived ? 0 : 1);
  expect(ipc.threadUnarchive).not.toHaveBeenCalled();
});

it("offers the same Markdown action in Chinese with the dark theme", async () => {
  useAppStore.getState().setSettings({ ...sampleSettings, language: "zhCn", theme: "dark" });
  const ipc = createMockIpc();
  renderWithProviders(<Workspace dark />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "会话操作" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "导出对话" }));
  const modal = within(screen.getByRole("dialog", { name: "导出对话" }));
  fireEvent.click(modal.getByRole("checkbox", { name: "时间戳" }));
  fireEvent.click(modal.getByRole("checkbox", { name: "工具调用、命令及输出" }));
  fireEvent.click(modal.getByRole("button", { name: "保存 Markdown…" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(ipc.threadExport).toHaveBeenCalledWith("thread-1", { ...defaults, timestamps: true, tools: true });
  expect(useAppStore.getState().toast?.message).toEqual("对话已保存为 Markdown 文件。");
});
