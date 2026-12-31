import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useCoreEvents } from "../hooks/useCoreEvents";
import type { CoreEvent, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { gate } from "../test/workspace";
import { Workspace } from "./Workspace";

function WorkspaceWithEvents() {
  useCoreEvents();
  return <Workspace />;
}

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

it("keeps the selected independent conversation visible when pinning into a collapsed group", async () => {
  const pinned = makeSessionSummary({
    title: "Already pinned",
    session: makeSession({ threadId: "other", pinOrder: 1 }),
  });
  let session = makeSession({ threadId: "solo", projectId: null, directoryId: 4 });
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project"
      ? [pinned] : [makeSessionSummary({ title: "Solo", session })],
    threadOpen: async () => makeSnapshot({ threadId: "solo", projectId: null, directoryId: 4, title: "Solo" }),
    sidebarChange: async () => { session = { ...session, pinOrder: 2 }; },
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Pinned" }));
  fireEvent.click(await screen.findByText("Solo"));
  await screen.findByRole("button", { current: "page" });
  const solo = within(screen.getByRole("region", { name: "Independent conversations" }));
  fireEvent.click(solo.getByRole("button", { name: "Thread actions" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Pin" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Independent conversations" })).toBeNull());
  expect(useAppStore.getState().activeThreadId).toBe("solo");
  const pins = within(screen.getByRole("region", { name: "Pinned" }));
  expect(await pins.findByRole("button", { current: "page" })).toHaveTextContent("Solo");
});

it("reveals a collapsed owner after unpinning the selected conversation", async () => {
  let session = makeSession({ pinOrder: 1 });
  useAppStore.getState().setSidebarLayout({
    ...sampleSettings.sidebarLayout, projectsCollapsed: true, collapsedProjects: [1],
  });
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title: "Example", session })] : [],
    sidebarChange: async () => { session = { ...session, pinOrder: null }; },
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByText("Example"));
  const pins = within(screen.getByRole("region", { name: "Pinned" }));
  fireEvent.click(pins.getByRole("button", { name: "Thread actions" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Unpin" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "Pinned" })).toBeNull());
  const projects = within(screen.getByRole("region", { name: "Projects" }));
  expect(await projects.findByRole("button", { current: "page" })).toHaveTextContent("Example");
});

it("shows a saved draft after an external restore while previewing the archive", async () => {
  let session = makeSession();
  let emit!: (event: CoreEvent) => void;
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title: "Example", session })] : [],
    subscribe: async (handler) => { emit = handler; return () => undefined; },
    draftsGet: async (target) => target.kind === "session"
      ? { target, input: { text: "Existing draft", attachments: [] }, revision: 2, updatedAt: 1 } : null,
  });
  function externalArchive(archived: boolean, seq: number) {
    session = { ...session, archivedAt: archived ? 1000 : null };
    act(() => {
      emit({ type: "thread", threadId: session.threadId, seq, event: { type: "archivedChanged", archived } });
      emit({ type: "sessionsChanged", scope: { kind: "project", projectId: 1 } });
    });
  }
  useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 12 }));
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByText("Example"));
  await screen.findByDisplayValue("Existing draft");
  fireEvent.click(screen.getByRole("button", { name: "Demo Project" }));
  externalArchive(true, 13);
  fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
  fireEvent.click(await screen.findByText("Example"));
  await screen.findByText(/Archived · Read only/);
  externalArchive(false, 14);
  const editor = await screen.findByRole("textbox", { name: "Message Codex…" });
  expect(editor).toHaveValue("Existing draft");
  expect(useAppStore.getState().destination).toMatchObject({ kind: "session", threadId: session.threadId });
  fireEvent.change(editor, { target: { value: "Existing draft x" } });
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(
    { kind: "session", threadId: session.threadId }, expect.objectContaining({ text: "Existing draft x" }),
  ));
});

it.each(["reselect", "leave and return"])("protects a restored draft during a slow read on %s", async (visit) => {
  let session = makeSession({ archivedAt: 1000 });
  let emit!: (event: CoreEvent) => void;
  const pending = gate();
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title: "Example", session })] : [],
    subscribe: async (handler) => { emit = handler; return () => undefined; },
    draftsGet: vi.fn<RelayIpc["draftsGet"]>(async (target) => {
      if (target.kind !== "session") return null;
      await pending.wait;
      return { target, input: { text: "Saved text", attachments: [] }, revision: 3, updatedAt: 2 };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot());
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
  fireEvent.click(await screen.findByText("Example"));
  await screen.findByText(/Archived · Read only/);
  session = { ...session, archivedAt: null };
  act(() => emit({ type: "sessionsChanged", scope: { kind: "project", projectId: 1 } }));
  await waitFor(() => expect(ipc.draftsGet).toHaveBeenCalledWith({ kind: "session", threadId: session.threadId }));
  expect(screen.queryByRole("textbox", { name: "Message Codex…" })).toBeNull();

  if (visit === "leave and return") fireEvent.click(screen.getByRole("button", { name: "Demo Project" }));
  fireEvent.click(await screen.findByText("Example"));
  expect(screen.queryByRole("textbox", { name: "Message Codex…" })).toBeNull();
  await act(async () => pending.release());
  await act(async () => { fireEvent.blur(window); });
  expect(ipc.draftsSave).not.toHaveBeenCalled();
  expect(await screen.findByDisplayValue("Saved text")).toBeVisible();
});

it("holds the editor until a restored draft can be read and lets the user retry", async () => {
  let session = makeSession({ archivedAt: 1000 });
  let emit!: (event: CoreEvent) => void;
  const pending = gate();
  let fail = true;
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title: "Example", session })] : [],
    subscribe: async (handler) => { emit = handler; return () => undefined; },
    draftsGet: vi.fn<RelayIpc["draftsGet"]>(async (target) => {
      if (target.kind !== "session") return null;
      await pending.wait;
      if (fail) throw new Error("Draft unavailable");
      return { target, input: { text: "Saved text", attachments: [] }, revision: 3, updatedAt: 2 };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot());
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
  fireEvent.click(await screen.findByText("Example"));
  await screen.findByText(/Archived · Read only/);
  session = { ...session, archivedAt: null };
  act(() => emit({ type: "sessionsChanged", scope: { kind: "project", projectId: 1 } }));
  await waitFor(() => expect(ipc.draftsGet).toHaveBeenCalledWith({ kind: "session", threadId: session.threadId }));
  expect(screen.queryByRole("textbox", { name: "Message Codex…" })).toBeNull();
  await act(async () => pending.release());
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(screen.queryByRole("textbox", { name: "Message Codex…" })).toBeNull();
  fail = false;
  fireEvent.click(retry);
  expect(await screen.findByDisplayValue("Saved text")).toBeVisible();
  expect(ipc.draftsSave).not.toHaveBeenCalled();
});

it("does not interrupt a turn that started after confirming a bulk deletion", async () => {
  const first = gate();
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? ["Alpha", "Beta"].map((threadId) =>
      makeSessionSummary({ title: threadId, session: makeSession({ threadId }) })) : [],
    threadDelete: vi.fn<RelayIpc["threadDelete"]>(async (id) => {
      if (id === "Alpha") await first.wait;
      return null;
    }),
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Select conversations" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select Alpha" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select Beta" }));
  fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "Delete permanently" })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
  await waitFor(() => expect(ipc.threadDelete).toHaveBeenCalledTimes(1));
  act(() => useThreadStore.getState().upsertSnapshot(
    makeSnapshot({ threadId: "Beta", status: "running", activeTurnId: "turn-1" }),
  ));
  await act(async () => first.release());
  expect(await screen.findByText("1 of 2 updated")).toBeVisible();
  expect(screen.getByText("Beta · Demo Project · Wait for the turn to finish")).toBeVisible();
  expect(ipc.threadDelete).toHaveBeenCalledExactlyOnceWith("Alpha", { onlyIfIdle: true });
});

it("preserves a bulk archive failure when the sidebar is hidden during the request", async () => {
  const pending = gate();
  const ipc = createMockIpc({
    threadArchive: vi.fn(async () => {
      await pending.wait;
      throw { code: "archive.running", message: "busy" };
    }),
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Select conversations" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "Select Fix the failing test" }));
  fireEvent.click(screen.getByRole("button", { name: "Archive" }));
  await waitFor(() => expect(ipc.threadArchive).toHaveBeenCalled());
  fireEvent.click(screen.getByRole("button", { name: "Hide sidebar" }));
  expect(screen.queryByRole("button", { name: "Archive" })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "Show sidebar" }));
  expect(await screen.findByRole("button", { name: "Archive" })).toBeDisabled();
  fireEvent.click(screen.getByRole("button", { name: "Hide sidebar" }));
  await act(async () => pending.release());
  fireEvent.click(await screen.findByRole("button", { name: "Show sidebar" }));
  await screen.findByRole("button", { name: "Hide sidebar" });
  expect(await screen.findByText(/Wait for the turn to finish/)).toBeInTheDocument();
});
