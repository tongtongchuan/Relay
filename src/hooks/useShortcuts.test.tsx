import type { ReactNode } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { sessionScope } from "../lib/conversations";
import { IpcProvider } from "../lib/ipc/context";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import {
  createMockIpc,
  makeSessionSummary,
  makeSnapshot,
  sampleProject,
  sampleSettings,
} from "../test/mockIpc";
import { createTestQueryClient } from "../test/render";
import type { useThreadActions } from "./useThreadActions";
import { useShortcuts } from "./useShortcuts";

describe("useShortcuts", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings(sampleSettings);
    useThreadStore.getState().reset();
  });

  it("handles new thread, sidebar, settings, interrupt and recent-thread shortcuts", async () => {
    const queryClient = createTestQueryClient();
    queryClient.setQueryData(queryKeys.projects, [sampleProject]);
    queryClient.setQueryData(queryKeys.sessions(sessionScope(1)), [
      makeSessionSummary({
        session: { ...makeSessionSummary().session, threadId: "old-thread" },
        title: "Old",
        updatedAt: 100,
      }),
      makeSessionSummary({
        session: { ...makeSessionSummary().session, threadId: "recent-thread", lastSentAt: 1_900_000_000_000 },
        title: "Recent",
        updatedAt: 200,
      }),
    ]);
    const solo = makeSessionSummary({ session: {
      ...makeSessionSummary().session, projectId: null, threadId: "solo", pinOrder: 1,
    } });
    queryClient.setQueryData(queryKeys.sessions(sessionScope(null)), [solo, solo]);
    const actions = {
      newThread: vi.fn(),
      persistSettings: vi.fn(),
      selectThread: vi.fn(),
      interrupt: vi.fn(async () => undefined),
    } as unknown as ReturnType<typeof useThreadActions>;
    const ipc = createMockIpc();
    const wrapper = ({ children }: { children: ReactNode }) => (
      <IpcProvider value={ipc}>
        <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
      </IpcProvider>
    );

    useAppStore.setState({ activeProjectId: 1, activeThreadId: "thread-1" });
    useThreadStore.getState().upsertSnapshot(
      makeSnapshot({ status: "running", activeTurnId: "turn-1" }),
    );
    renderHook(() => useShortcuts(actions, true), { wrapper });

    fireEvent.keyDown(window, { key: "n", ctrlKey: true });
    expect(actions.newThread).toHaveBeenCalledExactlyOnceWith(null);
    fireEvent.keyDown(window, { key: "n", metaKey: true });
    expect(actions.newThread).toHaveBeenCalledTimes(2);
    expect(actions.newThread).toHaveBeenLastCalledWith(null);

    fireEvent.keyDown(window, { key: "b", metaKey: true });
    expect(useAppStore.getState().sidebarVisible).toBe(false);
    expect(actions.persistSettings).toHaveBeenCalledWith({ sidebarVisible: false });

    fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    expect(useAppStore.getState().settingsOpen).toBe(true);
    useAppStore.getState().setSettingsOpen(false);

    fireEvent.keyDown(window, { key: "1", metaKey: true });
    expect(actions.selectThread).toHaveBeenCalledWith(null, "solo");
    fireEvent.keyDown(window, { key: "2", metaKey: true });
    expect(actions.selectThread).toHaveBeenLastCalledWith(1, "recent-thread");
    fireEvent.keyDown(window, { key: "3", metaKey: true });
    expect(actions.selectThread).toHaveBeenLastCalledWith(1, "old-thread");

    fireEvent.keyDown(window, { key: ".", ctrlKey: true });
    await waitFor(() => expect(actions.interrupt).toHaveBeenCalledWith("thread-1"));
    useAppStore.getState().openSubagent("thread-1", "child");
    fireEvent.keyDown(window, { key: ".", ctrlKey: true });
    fireEvent.keyDown(window, { key: ".", metaKey: true });
    expect(actions.interrupt).toHaveBeenCalledOnce();
  });
});
