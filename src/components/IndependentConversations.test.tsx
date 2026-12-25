import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useCoreEvents } from "../hooks/useCoreEvents";
import { independentTarget, projectTarget, sessionTarget } from "../lib/conversations";
import type { Draft, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { findEditor, gate } from "../test/workspace";
import { Workspace } from "./Workspace";

beforeEach(() => {
  useAppStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
  useThreadStore.getState().reset();
});

const solo = { projectId: null, directoryId: 3, threadId: "solo" };
const summary = makeSessionSummary({ session: makeSession(solo), title: "Meeting notes" });

function WithEvents() {
  useCoreEvents();
  return <Workspace />;
}

it("flushes a zero-project draft before idle exit and reuses one submission across double-click and retry", async () => {
  let quit!: (running?: boolean) => void;
  let draft: Draft | null = null;
  const delay = gate();
  const ipc = createMockIpc({
    projectsList: async () => [],
    subscribeQuitRequested: async (handler) => { quit = handler; return () => undefined; },
    draftsGet: async () => draft,
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, input) => {
      draft = { target, input, revision: (draft?.revision ?? 0) + 1, updatedAt: 1 };
      return draft;
    }),
    threadStart: vi.fn<RelayIpc["threadStart"]>()
      .mockImplementationOnce(async () => { await delay.wait; throw new Error("Start rejected"); })
      .mockResolvedValue(makeSnapshot(solo)),
  });
  const first = renderWithProviders(<WithEvents />, { ipc });
  const input = await findEditor();
  expect(screen.getByRole("button", { name: "Add project" })).toBeEnabled();
  fireEvent.change(input, { target: { value: "Quarterly report" } });
  await waitFor(() => expect(screen.getByRole("button", { name: "Plan mode" })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
  act(() => quit(false));
  await waitFor(() => expect(ipc.appConfirmQuit).toHaveBeenCalledOnce());
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(independentTarget, expect.objectContaining({
    text: "Quarterly report", options: expect.objectContaining({ planMode: true }),
  }));
  expect(ipc.threadStart).not.toHaveBeenCalled();
  first.unmount();
  useAppStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
  renderWithProviders(<Workspace />, { ipc: { ...ipc } });
  await waitFor(async () => expect(await findEditor()).toHaveValue("Quarterly report"));
  const send = screen.getByRole("button", { name: "Send" });
  fireEvent.click(send);
  fireEvent.click(send);
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledOnce());
  const payload = vi.mocked(ipc.threadStart).mock.calls[0][1];
  expect(payload.submissionId).toBeTruthy();
  expect(payload.options?.planMode).toBe(true);
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(independentTarget, payload);
  await act(async () => delay.release());
  expect(await screen.findByText("Start rejected")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Send" }));
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  expect(ipc.threadStart).toHaveBeenCalledTimes(2);
  expect(ipc.threadStart).toHaveBeenLastCalledWith(independentTarget, payload);
});

it("keeps independent and project inputs separate, and late success cannot clear or select a newer draft", async () => {
  const delay = gate();
  const ipc = createMockIpc({
    threadStart: vi.fn(async () => { await delay.wait; return makeSnapshot(solo); }),
  });
  renderWithProviders(<Workspace />, { ipc });
  fireEvent.change(await findEditor(), { target: { value: "Project notes" } });
  const [top, plus] = screen.getAllByRole("button", { name: "New thread" });
  fireEvent.click(top);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "Project notes", attachments: [] }));
  const independent = await findEditor();
  expect(independent).toHaveValue("");
  fireEvent.change(independent, { target: { value: "Standalone" } });
  fireEvent.keyDown(independent, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledOnce());
  fireEvent.change(independent, { target: { value: "New draft" } });
  fireEvent.click(plus);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenLastCalledWith(independentTarget, { text: "New draft", attachments: [] }));
  await act(async () => delay.release());
  expect(useAppStore.getState()).toMatchObject({ activeProjectId: 1, activeThreadId: null });
  expect(ipc.draftsClear).not.toHaveBeenCalled();
});

it("keeps the shared-folder reminder next to the open action on a reopened fork", async () => {
  const fork = makeSessionSummary({ session: makeSession({ ...solo, forkedFrom: "source" }), title: "Fork" });
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "independent" ? [fork] : [],
    threadOpen: async () => makeSnapshot(solo),
    resolveTarget: async () => ({
      cwd: "/tmp/notes", scope: { kind: "independent" }, roots: ["/tmp/notes"],
      directory: { id: 3, path: "/tmp/notes", source: "relay" }, folderRevision: null,
    }),
  });
  renderWithProviders(<Workspace />, { ipc });
  fireEvent.click(await screen.findByText("Fork"));
  const folder = await screen.findByRole("button", { name: "Open in file manager" });
  expect(folder).toHaveTextContent("Shared folder");
  expect(folder).toHaveAccessibleDescription(/File changes are visible in both/);
  expect(folder.title).toContain("/tmp/notes");
  fireEvent.click(folder);
  expect(ipc.shellOpenPath).toHaveBeenCalledWith(sessionTarget("solo"));
});

it.each([false, true])("places independent sessions after projects and asks separately about trash (%s)", async (checked) => {
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "independent" ? [summary] : [],
    trashCandidate: vi.fn(async () => "/tmp/notes"),
    threadDelete: vi.fn(async () => checked ? "/tmp/.relay-test/work" : null),
    resolveTarget: async () => ({
      cwd: "/tmp/notes", scope: { kind: "independent" }, roots: ["/tmp/notes"],
      directory: { id: 3, path: "/tmp/notes", source: "relay" }, folderRevision: null,
    }),
    threadOpen: vi.fn(async () => makeSnapshot(solo)),
  });
  renderWithProviders(<Workspace />, { ipc });
  const row = await screen.findByText("Meeting notes");
  const project = await screen.findByRole("button", { name: "Demo Project" });
  expect(project.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(row);
  fireEvent.click(await screen.findByRole("button", { name: "Open in file manager" }));
  expect(ipc.shellOpenPath).toHaveBeenCalledWith(sessionTarget("solo"));
  fireEvent.click(screen.getByRole("button", { name: "Thread actions" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Delete" }));
  const dialog = within(await screen.findByRole("dialog"));
  const box = await dialog.findByRole("checkbox", { name: /Move working folder to trash/ });
  expect(box).not.toBeChecked();
  if (checked) fireEvent.click(box);
  fireEvent.click(dialog.getByRole("button", { name: "Delete permanently" }));
  await waitFor(() => expect(ipc.threadDelete).toHaveBeenCalledExactlyOnceWith("solo", checked ? "/tmp/notes" : undefined));
  if (checked) {
    await waitFor(() => expect(useAppStore.getState().toast?.message).toContain("/tmp/.relay-test/work"));
  }
});

it("drains a new edit while idle quit is waiting for an earlier save", async () => {
  let quit!: (running?: boolean) => void;
  const first = gate();
  const second = gate();
  const ipc = createMockIpc({
    projectsList: async () => [],
    subscribeQuitRequested: async (handler) => { quit = handler; return () => undefined; },
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, input) => {
      await (input.text === "before" ? first : second).wait;
      return { target, input, revision: 1, updatedAt: 1 };
    }),
  });
  renderWithProviders(<WithEvents />, { ipc });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "before" } });
  act(() => quit(false));
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledOnce());
  fireEvent.change(editor, { target: { value: "after" } });
  await act(async () => first.release());
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenLastCalledWith(independentTarget, { text: "after", attachments: [] }));
  expect(ipc.appConfirmQuit).not.toHaveBeenCalled();
  await act(async () => second.release());
  await waitFor(() => expect(ipc.appConfirmQuit).toHaveBeenCalledExactlyOnceWith(false));
});

it("checks a lost success receipt without saving the submitted draft again", async () => {
  const ipc = createMockIpc({
    projectsList: async () => [],
    threadStart: vi.fn<RelayIpc["threadStart"]>()
      .mockRejectedValueOnce(new Error("Reply lost"))
      .mockResolvedValue(makeSnapshot(solo)),
  });
  renderWithProviders(<Workspace />, { ipc });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "notes" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  expect(await screen.findByText("Reply lost")).toBeVisible();
  const saved = vi.mocked(ipc.draftsSave).mock.calls.length;
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
  expect(ipc.draftsSave).toHaveBeenCalledTimes(saved);
  const calls = vi.mocked(ipc.threadStart).mock.calls;
  expect(calls[1]).toEqual(calls[0]);
});

it("keeps a failed exit save in the editor and lets the user retry", async () => {
  let quit!: (running?: boolean) => void;
  const ipc = createMockIpc({
    projectsList: async () => [],
    subscribeQuitRequested: async (handler) => { quit = handler; return () => undefined; },
    draftsSave: vi.fn<RelayIpc["draftsSave"]>()
      .mockRejectedValueOnce(new Error("Write failed"))
      .mockRejectedValueOnce(new Error("Write failed"))
      .mockImplementation(async (target, input) => ({ target, input, revision: 1, updatedAt: 1 })),
  });
  renderWithProviders(<WithEvents />, { ipc });
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "must keep" } });
  act(() => quit(false));
  await waitFor(() => expect(useAppStore.getState().toast?.message).toContain("Could not save the draft"));
  expect(ipc.appConfirmQuit).not.toHaveBeenCalled();
  expect(editor).toHaveValue("must keep");
  act(() => quit(false));
  await waitFor(() => expect(ipc.appConfirmQuit).toHaveBeenCalledExactlyOnceWith(false));
  expect(ipc.draftsSave).toHaveBeenCalledTimes(3);
});
