import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import type { Draft, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSnapshot, sampleProject, sampleSettings } from "../test/mockIpc";
import { pasteImages } from "../test/pasteImages";
import { renderWithProviders } from "../test/render";
import { Workspace } from "./Workspace";

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

function gate() {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  return { wait, release };
}

const select = (id: number) => act(() => useAppStore.getState().selectProject(id));
const projectsList = async () => [sampleProject, { ...sampleProject, id: 2, displayName: "Second" }];
const openFirst = () => act(() => useAppStore.getState().setActiveThreadId("thread-1", 1));
const editor = () => screen.findByRole("textbox", { name: "Message Codex…" });

it.each(["draft", "image"])("appends a paste to the stored draft when the %s loads first", async (first) => {
  const reading = gate();
  const saving = gate();
  const old: Draft = {
    projectId: 1, text: "keep this", updatedAt: 1,
    attachments: [{ id: "old", path: "/tmp/old.png", name: "old.png", mimeType: "image/png" }],
  };
  const ipc = createMockIpc({
    draftsGet: async () => { await reading.wait; return old; },
    attachmentSave: vi.fn(async (name: string) => {
      await saving.wait;
      return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await editor();
  pasteImages(input, "pasted.png");
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
  if (first === "draft") {
    await act(async () => reading.release());
    await screen.findByText("old.png");
    await act(async () => saving.release());
  } else {
    await act(async () => saving.release());
    fireEvent.blur(window);
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    await act(async () => reading.release());
  }
  await screen.findByText("pasted.png");
  expect(input).toHaveValue(old.text);
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalled());
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(1, old.text, [
    old.attachments[0], expect.objectContaining({ name: "pasted.png" }),
  ]);
});

it("keeps the selected project when a first send waits for a draft save before IPC", async () => {
  const saving = gate();
  const ipc = createMockIpc({
    projectsList,
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (projectId, text, attachments) => {
      await saving.wait;
      return { projectId, text, attachments, updatedAt: 2 };
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await editor();
  fireEvent.change(input, { target: { value: "first" } });
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledOnce());
  fireEvent.keyDown(input, { key: "Enter" });
  select(2);
  expect(ipc.threadStart).not.toHaveBeenCalled();
  await act(async () => saving.release());
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledOnce());
  expect(useAppStore.getState()).toMatchObject({ activeProjectId: 2, activeThreadId: null });
});

it("keeps Read only when an older Plan mode check finishes after leaving and returning", async () => {
  const validation = gate();
  const snapshot = makeSnapshot();
  snapshot.options.approvalPreset = "workspaceWrite";
  let stored = snapshot.options;
  let seq = snapshot.seq;
  const ipc = createMockIpc({
    projectsList,
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => {
      if (options.planMode) await validation.wait;
      stored = options;
      return { options, seq: ++seq };
    }),
  });
  useThreadStore.getState().upsertSnapshot(snapshot);
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  const plan = await screen.findByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(plan);
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledOnce());
  select(2);
  await editor();
  openFirst();
  fireEvent.click(await screen.findByRole("button", { name: /Approval/ }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Read only" }));
  await act(async () => validation.release());
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledTimes(2));
  expect(stored).toMatchObject({ approvalPreset: "readOnly", planMode: true });
});

it("reports failed image saves after a project switch and return", async () => {
  const saving = gate();
  const ipc = createMockIpc({
    projectsList,
    attachmentSave: vi.fn(async () => { await saving.wait; throw new Error("image save failed"); }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await editor();
  fireEvent.change(input, { target: { value: "message" } });
  pasteImages(input, "pasted.png");
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
  select(2);
  await waitFor(() => expect(screen.getByRole("textbox", { name: "Message Codex…" })).toHaveValue(""));
  select(1);
  await screen.findByDisplayValue("message");
  await act(async () => saving.release());
  expect(await screen.findByRole("alert")).toHaveTextContent("image save failed");
});

it.each([
  { shortcut: "Enter", ctrlKey: false, metaKey: false },
  { shortcut: "Ctrl+Enter", ctrlKey: true, metaKey: false },
  { shortcut: "Cmd+Enter", ctrlKey: false, metaKey: true },
])("explains a running /compact rejection on $shortcut while Plan is pending", async ({ ctrlKey, metaKey }) => {
  const saving = gate();
  const ipc = createMockIpc({
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => {
      await saving.wait;
      return { options, seq: 2 };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "running", activeTurnId: "turn-1" }));
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  const plan = await screen.findByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(plan);
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledOnce());
  const input = await editor();
  fireEvent.change(input, { target: { value: "/compact" } });
  fireEvent.keyDown(input, { key: "Enter", ctrlKey, metaKey });
  const message = screen.queryByRole("alert")?.textContent;
  await act(async () => saving.release());
  expect(input).toHaveValue("/compact");
  expect(ipc.threadCompact).not.toHaveBeenCalled();
  expect(ipc.threadSend).not.toHaveBeenCalled();
  expect(ipc.threadSteer).not.toHaveBeenCalled();
  expect(message).toEqual("Wait for the current turn to finish before running /compact.");
});
