import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { projectTarget, sessionScope } from "../lib/conversations";
import { useCoreEvents } from "../hooks/useCoreEvents";
import type { CoreEvent, Draft, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import {
  createMockIpc,
  makeSession,
  makeSessionSummary,
  makeSnapshot,
  sampleSettings,
} from "../test/mockIpc";
import { pasteImages } from "../test/pasteImages";
import { renderWithProviders } from "../test/render";
import { findEditor, gate, openFirst, projectsList, select } from "../test/workspace";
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
  let seq = 1;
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
      // The options event has not reached the editor yet.
      publish({ type: "sessionsChanged", scope: sessionScope(1) });
      return { options, seq: ++seq };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({
    status: "error", options: session.options,
  }));
  openFirst();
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
  let saved: Draft = { target: projectTarget(1), revision: 1, input: { text: "before", attachments: [] }, updatedAt: 1 };
  const { wait: pending, release: finish } = gate();
  const ipc = createMockIpc({
    projectsList,
    sessionsList: async () => [],
    draftsGet: async (target) => target.kind === "newProject" && target.projectId === 1 ? saved : null,
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, { text, attachments, options }) => {
      await pending;
      saved = { target, revision: 2, input: { text, attachments, options }, updatedAt: 2 };
      return saved;
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  await waitFor(() => expect(input).toHaveValue("before"));
  // Wait for capabilities before starting the debounced edit. The gate
  // below deliberately blocks the first write until we return.
  const plan = () => screen.getByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan()).toBeEnabled());
  fireEvent.change(input, { target: { value: "newer" } });
  fireEvent.click(plan());
  select(2);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "newer", attachments: [], options: expect.objectContaining({ planMode: true }) }));
  await waitFor(() => expect(plan()).toBeEnabled());
  expect(plan()).toHaveAttribute("aria-pressed", "false");
  select(1);
  const reloaded = await findEditor();
  await act(async () => finish());
  expect(saved.input.text).toBe("newer");
  await waitFor(() => expect(reloaded).toHaveValue("newer"));
  expect(plan()).toHaveAttribute("aria-pressed", "true");
  fireEvent.change(reloaded, { target: { value: "  " } });
  expect(plan()).toHaveAttribute("aria-pressed", "false");
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsClear).toHaveBeenCalledWith(projectTarget(1)));
});

it("prevents sending a partial paste when the second image is still saving", async () => {
  const first = gate();
  const second = gate();
  const ipc = createMockIpc({
    attachmentSave: vi.fn(async (name) => {
      await (name === "first.png" ? first : second).wait;
      return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot());
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "both images" } });
  pasteImages(editor, "first.png", "second.png");
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledWith("first.png", expect.any(String)));
  await act(async () => first.release());
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledTimes(2));
  fireEvent.keyDown(editor, { key: "Enter" });
  const sentEarly = vi.mocked(ipc.threadSubmitDraft).mock.calls.length;
  await act(async () => second.release());
  expect(sentEarly).toBe(0);
  await screen.findByText("second.png");
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledExactlyOnceWith(
    "thread-1", expect.any(Number), { type: "send" },
  ));
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(
    { kind: "session", threadId: "thread-1" }, { text: "both images", attachments: [
      expect.objectContaining({ name: "first.png" }),
      expect.objectContaining({ name: "second.png" }),
    ] },
  );
});

it("reports a failed save and retains the unsaved input across navigation", async () => {
  const ipc = createMockIpc({
    projectsList,
    sessionsList: async () => [],
    draftsGet: async (target) => ({ target, revision: 1, input: { text: "old", attachments: [] }, updatedAt: 1 }),
    draftsSave: vi.fn(async () => { throw new Error("Draft could not be saved"); }),
  });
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
  const { wait: pending, release: finish } = gate();
  const ipc = createMockIpc({
    projectsList,
    sessionsList: async () => [],
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, { text, attachments }) => {
      saved = { target, revision: 2, input: { text, attachments }, updatedAt: Date.now() };
      return saved;
    }),
    draftsGet: async (target) => target.kind === "newProject" && target.projectId === 1 ? saved : null,
    attachmentSave: vi.fn(async (name: string) => {
      await pending;
      return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
    }),
    threadStart: vi.fn(async () => {
      await pending;
      return makeSnapshot();
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "message" } });

  async function paste() {
    pasteImages(editor, "first.png", "second.png");
    await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledTimes(2));
  }

  async function returnToDraft() {
    select(2);
    await waitFor(() => expect(screen.getByRole("textbox", { name: "Message Codex…" })).toHaveValue(""));
    select(1);
    return screen.findByDisplayValue("message");
  }

  return { ipc, editor, paste, returnToDraft, finish };
}

it("preserves edits made after pasting when the images finish saving after navigation", async () => {
  const { ipc, editor, paste, finish } = await projectDraftWithPendingWork();
  await paste();
  fireEvent.change(editor, { target: { value: "newer" } });
  select(2);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenLastCalledWith(projectTarget(1), { text: "newer", attachments: [] }));
  await act(async () => finish());
  await waitFor(async () => expect((await ipc.draftsGet(projectTarget(1)))?.input).toMatchObject({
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
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(projectTarget(1), { text: "message", attachments: [
      expect.objectContaining({ name: "first.png" }),
      expect.objectContaining({ name: "second.png" }),
    ] }, expect.any(Number)));
});

it("cannot start the same draft twice across project changes", async () => {
  const { ipc, editor, returnToDraft, finish } = await projectDraftWithPendingWork();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledTimes(1));
  const returned = await returnToDraft();
  await act(async () => { fireEvent.keyDown(returned, { key: "Enter" }); });
  await act(async () => finish());
  expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(projectTarget(1), { text: "message", attachments: [] }, expect.any(Number));
});
