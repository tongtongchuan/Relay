import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useCoreEvents } from "../hooks/useCoreEvents";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeProject, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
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

it("reveals a restored preview even when the active sidebar filter excludes it", async () => {
  let session = makeSession({ archivedAt: 1000 });
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title: "Example", session })] : [],
    threadUnarchive: async () => {
      session = { ...session, archivedAt: null };
      return session;
    },
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  await screen.findByRole("button", { name: "Archived 1" });
  fireEvent.change(screen.getByRole("textbox", { name: "Search" }), { target: { value: "Other" } });
  fireEvent.click(screen.getByRole("button", { name: "Archived 1" }));
  fireEvent.click(await screen.findByText("Example"));
  await screen.findByText(/Archived · Read only/);
  fireEvent.click(screen.getByRole("button", { name: "Unarchive" }));
  await screen.findByRole("textbox", { name: "Message Codex…" });
  expect(useAppStore.getState().destination).toMatchObject({ kind: "session", threadId: session.threadId });
  expect(screen.queryByRole("button", { current: "page" })).toBeInTheDocument();
});

it("reveals the selected conversation if its new title stops matching the filter", async () => {
  let title = "Alpha";
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ title })] : [],
    threadRename: vi.fn(async (_id: string, name: string) => { title = name; }),
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByText("Alpha"));
  const filter = screen.getByRole("textbox", { name: "Search" });
  fireEvent.change(filter, { target: { value: "Alpha" } });
  fireEvent.click(screen.getByRole("button", { name: "Thread actions" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Thread title" }), { target: { value: "Beta" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => expect(screen.getByRole("button", { current: "page" })).toHaveTextContent("Beta"));
  expect(filter).toHaveValue("");
});

it("updates the open pin context menu after the active turn ends", async () => {
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project"
      ? [makeSessionSummary({ title: "Example", session: makeSession({ pinOrder: 1 }) })] : [],
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "running", seq: 1, activeTurnId: "turn-1" }));
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  const pins = within(await screen.findByRole("region", { name: "Pinned" }));
  fireEvent.contextMenu(pins.getByText("Example"));
  expect(screen.getByRole("menuitem", { name: /Archive/ })).toBeDisabled();
  expect(screen.getByRole("menuitem", { name: "Delete" })).toBeDisabled();
  act(() => useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "idle", seq: 2, activeTurnId: null })));
  expect(screen.queryByRole("img", { name: /Running/ })).toBeNull();
  expect(screen.getByRole("menuitem", { name: /Archive/ })).toBeEnabled();
  expect(screen.getByRole("menuitem", { name: "Delete" })).toBeEnabled();
  expect(screen.queryByRole("menuitem", { name: /Interrupt/ })).toBeNull();
});

it("distinguishes same-title conversations in the bulk confirmation and outcome", async () => {
  const ipc = createMockIpc({
    projectsList: async () => [makeProject(1, "First"), makeProject(2, "Second")],
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({
      title: "Notes", session: makeSession({ projectId: scope.projectId, threadId: "notes-" + scope.projectId }),
    })] : [],
    threadArchive: async (id) => {
      if (id === "notes-1") throw { code: "archive.running", message: "busy" };
      return makeSession({ projectId: 2, threadId: id, archivedAt: 1000, codexArchivePending: true });
    },
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  await waitFor(() => expect(screen.queryAllByText("Notes")).toHaveLength(2));
  fireEvent.click(screen.getByRole("button", { name: "Select conversations" }));
  for (const box of screen.getAllByRole("checkbox", { name: /Select Notes/ })) fireEvent.click(box);
  fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  const labels = within(screen.getByRole("alert")).getAllByRole("listitem").map((row) => row.textContent);
  expect(labels).toEqual(["Notes · First", "Notes · Second"]);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  fireEvent.click(screen.getByRole("button", { name: "Archive" }));
  const report = (await screen.findByText("1 of 2 updated")).parentElement!;
  const outcomes = Array.from(report.children, (row) => row.textContent ?? "");
  expect(outcomes.find((line) => line.includes("Wait for the turn to finish"))).toContain("First");
  expect(outcomes.find((line) => line.includes("Archive sync pending"))).toContain("Second");
});

it("disambiguates duplicate archived titles within one owner through confirmation and deletion", async () => {
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? ["a", "b"].map((threadId) =>
      makeSessionSummary({ title: "Notes", session: makeSession({ threadId, archivedAt: 1000 }) })) : [],
    threadUnsent: async (threadId) => [[{
      input: { text: "unsent content", attachments: [] }, revision: 2, updatedAt: 1,
      target: { kind: "session", threadId },
    }], []],
    threadDelete: vi.fn(async () => { throw { code: "archive.running", message: "busy" }; }),
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: "Archived 2" }));
  for (const box of screen.getAllByRole("checkbox", { name: "Select Notes" })) fireEvent.click(box);
  fireEvent.click(screen.getByRole("button", { name: "Delete" }));
  const labels = within(screen.getByRole("alert")).getAllByRole("listitem").map((row) => row.textContent);
  expect(labels).toEqual(["Notes · Demo Project · a", "Notes · Demo Project · b"]);
  await waitFor(() => expect(screen.getByRole("button", { name: "Delete permanently" })).toBeEnabled());
  expect(screen.getByText(/also remove unsent drafts/)).toBeVisible();
  expect(screen.queryByText("unsent content")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
  await screen.findByText("0 of 2 updated");
  for (const label of labels) expect(screen.getByText(label + " · Wait for the turn to finish")).toBeVisible();
});

it("names the conversation and warns about a local queue, then locks deletion if a turn starts", async () => {
  const ipc = createMockIpc({
    threadUnsent: async (threadId) => [[], [{
      threadId, id: 1, orderIndex: 0, createdAt: 12, text: "private queued message", attachments: [],
      deliveryUncertain: false, heldForImages: false,
    }]],
  });
  renderWithProviders(<WorkspaceWithEvents />, { ipc });
  fireEvent.contextMenu(await screen.findByText("Fix the failing test"));
  fireEvent.click(screen.getByRole("menuitem", { name: "Delete" }));
  const dialog = within(await screen.findByRole("dialog"));
  expect(dialog.getByText("Fix the failing test")).toBeVisible();
  expect(await dialog.findByText(/also remove unsent drafts/)).toBeVisible();
  expect(dialog.queryByText("private queued message")).toBeNull();
  const remove = dialog.getByRole("button", { name: "Delete permanently" });
  expect(remove).toBeEnabled();
  act(() => useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "running" })));
  expect(remove).toBeDisabled();
  fireEvent.click(remove);
  expect(ipc.threadDelete).not.toHaveBeenCalled();
});
