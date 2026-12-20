import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useCoreEvents } from "../hooks/useCoreEvents";
import type { CoreEvent, Draft, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import {
  createMockIpc,
  makeSession,
  makeSessionSummary,
  makeSnapshot,
  sampleProject,
  sampleSettings,
} from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Workspace } from "./Workspace";

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

function WorkspaceWithEvents() {
  useCoreEvents();
  return <Workspace />;
}

it("keeps the saved approval preset when the next edit only changes plan mode", async () => {
  let session = makeSession();
  session.options.approvalPreset = "workspaceWrite";
  let publish!: (event: CoreEvent) => void;
  const ipc = createMockIpc({
    subscribe: async (callback) => {
      publish = callback;
      return () => undefined;
    },
    sessionsList: async () => [makeSessionSummary({ session })],
    threadSetOptions: vi.fn(async (_, options) => {
      session = { ...session, options };
      // A disconnected runtime currently emits only this event.
      publish({ type: "sessionsChanged", projectId: 1 });
      return session;
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({
    status: "error", options: session.options,
  }));
  useAppStore.getState().setActiveThreadId("thread-1", 1);
  renderWithProviders(<WorkspaceWithEvents />, { ipc });

  const plan = await screen.findByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: /Approval/ }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Read only" }));
  await waitFor(() => expect(session.options.approvalPreset).toBe("readOnly"));
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(plan);
  await waitFor(() => expect(session.options.planMode).toBe(true));
  expect(session.options.approvalPreset).toBe("readOnly");
});

it("shows the latest draft on a quick return to a project during a save", async () => {
  let saved: Draft = { projectId: 1, text: "before", attachments: [], updatedAt: 1 };
  let finish!: () => void;
  const pending = new Promise<void>((resolve) => { finish = resolve; });
  const ipc = createMockIpc({
    projectsList: async () => [sampleProject, { ...sampleProject, id: 2, displayName: "Second" }],
    sessionsList: async () => [],
    draftsGet: async (id) => id === 1 ? saved : null,
    draftsSave: vi.fn(async (projectId, text, attachments) => {
      await pending;
      saved = { projectId, text, attachments, updatedAt: 2 };
      return saved;
    }),
  });
  const select = (id: number) => act(() => useAppStore.getState().selectProject(id));
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const editor = () => screen.findByRole("textbox", { name: "Message Codex…" });
  const input = await editor();
  await waitFor(() => expect(input).toHaveValue("before"));
  fireEvent.change(input, { target: { value: "newer" } });
  select(2);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(1, "newer", []));
  select(1);
  const reloaded = await editor();
  await act(async () => finish());
  expect(saved.text).toBe("newer");
  await waitFor(() => expect(reloaded).toHaveValue("newer"));
});

it("prevents sending a partial paste when the second image is still saving", async () => {
  let firstSaved!: () => void;
  let secondSaved!: () => void;
  const first = new Promise<void>((resolve) => { firstSaved = resolve; });
  const second = new Promise<void>((resolve) => { secondSaved = resolve; });
  const ipc = createMockIpc({
    attachmentSave: vi.fn(async (name) => {
      await (name === "first.png" ? first : second);
      return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot());
  useAppStore.getState().setActiveThreadId("thread-1", 1);
  renderWithProviders(<Workspace />, { ipc });
  const editor = await screen.findByRole("textbox", { name: "Message Codex…" });
  fireEvent.change(editor, { target: { value: "both images" } });
  const items = ["first.png", "second.png"].map((name) => ({
    kind: "file",
    type: "image/png",
    getAsFile: () => new File(["data"], name, { type: "image/png" }),
  }));
  fireEvent.paste(editor, { clipboardData: { items } });
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledWith("first.png", expect.any(String)));
  await act(async () => firstSaved());
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledTimes(2));
  fireEvent.keyDown(editor, { key: "Enter" });
  const sentEarly = vi.mocked(ipc.threadSend).mock.calls.length;
  await act(async () => secondSaved());
  expect(sentEarly).toBe(0);
  await screen.findByText("second.png");
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(ipc.threadSend).toHaveBeenCalledExactlyOnceWith(
    "thread-1", "both images", [
      expect.objectContaining({ name: "first.png" }),
      expect.objectContaining({ name: "second.png" }),
    ],
  ));
});

it("reports a failed save and retains the unsaved input across navigation", async () => {
  const ipc = createMockIpc({
    projectsList: async () => [sampleProject, { ...sampleProject, id: 2, displayName: "Second" }],
    sessionsList: async () => [],
    draftsGet: async (projectId) => ({ projectId, text: "old", attachments: [], updatedAt: 1 }),
    draftsSave: vi.fn(async () => { throw new Error("Draft could not be saved"); }),
  });
  const select = (id: number) => act(() => useAppStore.getState().selectProject(id));
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const editor = await screen.findByDisplayValue("old");
  fireEvent.change(editor, { target: { value: "unsaved" } });
  select(2);
  await waitFor(() => expect(useAppStore.getState().toast).toMatchObject({
    tone: "error", message: "Draft could not be saved",
  }));
  select(1);
  expect(await screen.findByDisplayValue("unsaved")).toBeInTheDocument();
});

async function projectDraftWithPendingWork() {
  let saved: Draft | null = null;
  let finish!: () => void;
  const pending = new Promise<void>((resolve) => { finish = resolve; });
  const ipc = createMockIpc({
    projectsList: async () => [sampleProject, { ...sampleProject, id: 2, displayName: "Second" }],
    sessionsList: async () => [],
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (projectId, text, attachments) => {
      saved = { projectId, text, attachments, updatedAt: Date.now() };
      return saved;
    }),
    draftsGet: async (id) => id === 1 ? saved : null,
    attachmentSave: vi.fn(async (name: string) => {
      await pending;
      return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
    }),
    threadStart: vi.fn(async () => {
      await pending;
      return makeSnapshot();
    }),
  });
  const select = (id: number) => act(() => useAppStore.getState().selectProject(id));
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const editor = await screen.findByRole("textbox", { name: "Message Codex…" });
  fireEvent.change(editor, { target: { value: "message" } });

  async function paste() {
    const items = ["first.png", "second.png"].map((name) => ({
      kind: "file",
      type: "image/png",
      getAsFile: () => new File(["data"], name, { type: "image/png" }),
    }));
    fireEvent.paste(editor, { clipboardData: { items } });
    await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledTimes(2));
  }

  async function returnToDraft() {
    select(2);
    await waitFor(() => expect(screen.getByRole("textbox", { name: "Message Codex…" })).toHaveValue(""));
    select(1);
    return screen.findByDisplayValue("message");
  }

  return { ipc, select, editor, paste, returnToDraft, finish };
}

it("preserves edits made after pasting when the images finish saving after navigation", async () => {
  const { ipc, select, editor, paste, finish } = await projectDraftWithPendingWork();
  await paste();
  fireEvent.change(editor, { target: { value: "newer" } });
  select(2);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenLastCalledWith(1, "newer", []));
  await act(async () => finish());
  await waitFor(async () => expect(await ipc.draftsGet(1)).toMatchObject({
    text: "newer", attachments: [{ name: "first.png" }, { name: "second.png" }],
  }));
});

it("keeps delivery blocked after returning to a draft with a pending paste", async () => {
  const { ipc, paste, returnToDraft, finish } = await projectDraftWithPendingWork();
  await paste();
  const returned = await returnToDraft();
  await act(async () => { fireEvent.keyDown(returned, { key: "Enter" }); });
  const earlyCalls = vi.mocked(ipc.threadStart).mock.calls.slice();
  await act(async () => finish());
  expect(earlyCalls).toEqual([]);
  await screen.findByText("second.png");
  fireEvent.keyDown(returned, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(
    1, "message", [
      expect.objectContaining({ name: "first.png" }),
      expect.objectContaining({ name: "second.png" }),
    ],
  ));
});

it("cannot start the same draft twice across project changes", async () => {
  const { ipc, editor, returnToDraft, finish } = await projectDraftWithPendingWork();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledTimes(1));
  const returned = await returnToDraft();
  await act(async () => { fireEvent.keyDown(returned, { key: "Enter" }); });
  await act(async () => finish());
  expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(1, "message", []);
});
