import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useCoreEvents } from "../hooks/useCoreEvents";
import { useShortcuts } from "../hooks/useShortcuts";
import { useThreadActions } from "../hooks/useThreadActions";
import type { CoreEvent, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeProject, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Workspace } from "./Workspace";

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

function FullWorkspace() {
  const actions = useThreadActions();
  useShortcuts(actions, true);
  useCoreEvents();
  return <Workspace />;
}

it("reveals the selected row when navigating back across a filter", async () => {
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? ["Alpha", "Beta"].map((title) =>
      makeSessionSummary({ title, session: makeSession({ threadId: title, pinOrder: title === "Alpha" ? 1 : null }) })) : [],
    threadOpen: async (threadId) => makeSnapshot({ threadId, title: threadId }),
  });
  renderWithProviders(<FullWorkspace />, { ipc });
  fireEvent.click((await screen.findAllByText("Alpha"))[0]);
  expect(useAppStore.getState().activeThreadId).toBe("Alpha");
  fireEvent.change(screen.getByRole("textbox", { name: "Search" }), { target: { value: "Beta" } });
  fireEvent.click(await screen.findByText("Beta"));
  expect(useAppStore.getState().activeThreadId).toBe("Beta");
  expect(screen.getByRole("textbox", { name: "Search" })).toHaveValue("Beta");
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(useAppStore.getState().activeThreadId).toBe("Alpha");
  expect(screen.queryAllByRole("button", { current: "page" }).length).toBeGreaterThan(0);
});

it("reveals a selected row after a send moves it to the top", async () => {
  let emit!: (event: CoreEvent) => void;
  let latest = 1;
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [] : Array.from({ length: 30 }, (_, i) =>
      makeSessionSummary({
        title: "Thread " + i,
        session: makeSession({
          threadId: "item-" + i, projectId: null, directoryId: i + 1, lastSentAt: i === 0 ? latest : i + 1,
        }),
      })),
    threadOpen: async (threadId) => makeSnapshot({ threadId, projectId: null, directoryId: 1, title: "Thread 0" }),
    subscribe: async (handler) => { emit = handler; return () => undefined; },
  });
  renderWithProviders(<FullWorkspace />, { ipc });
  fireEvent.click(await screen.findByText("Thread 0"));
  const selected = await screen.findByRole("button", { current: "page" });
  const scroll = vi.spyOn(selected, "scrollIntoView");
  act(() => useThreadStore.getState().upsertSnapshot(makeSnapshot({ threadId: "item-1", status: "running" })));
  expect(scroll).not.toHaveBeenCalled();
  latest = 100;
  act(() => emit({ type: "sessionsChanged", scope: { kind: "independent" } }));
  await waitFor(() => expect(screen.getAllByText(/^Thread [0-9]+$/)[0]).toHaveTextContent("Thread 0"));
  expect(scroll).toHaveBeenCalled();
});

it("does not reload unrelated pinned projects after reordering within a project", async () => {
  let emit!: (event: CoreEvent) => void;
  let swapped = false;
  const ipc = createMockIpc({
    projectsList: async () => [makeProject(1, "One"), makeProject(2, "Two")],
    sessionsList: vi.fn<RelayIpc["sessionsList"]>(async (scope) => {
      if (scope.kind !== "project") return [];
      const { projectId } = scope;
      const titles = projectId === 2 ? ["Gamma"] : swapped ? ["Beta", "Alpha"] : ["Alpha", "Beta"];
      return titles.map((title, index) => makeSessionSummary({
        title, session: makeSession({ threadId: title, projectId, pinOrder: projectId === 2 ? 1 : 3 - index }),
      }));
    }),
    subscribe: async (handler) => { emit = handler; return () => undefined; },
    sidebarChange: async () => {
      swapped = true;
      emit({ type: "sessionsChanged", scope: { kind: "project", projectId: 1 } });
    },
  });
  renderWithProviders(<FullWorkspace />, { ipc });
  await screen.findByRole("button", { name: "Reorder Gamma" });
  vi.mocked(ipc.sessionsList).mockClear();
  fireEvent.keyDown(screen.getByRole("button", { name: "Reorder Alpha" }), { key: "ArrowDown" });
  await waitFor(() => expect(screen.getAllByRole("button", { name: /^Reorder (Alpha|Beta)/ })[0])
    .toHaveAccessibleName("Reorder Beta"));
  expect(ipc.sessionsList).toHaveBeenCalledExactlyOnceWith({ kind: "project", projectId: 1 }, true);
});
