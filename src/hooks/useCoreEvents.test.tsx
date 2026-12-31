import { useQueryClient } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { independentTarget, projectTarget, sessionScope, sessionTarget } from "../lib/conversations";
import type { CoreEvent, ThreadGoal, ThreadSnapshot } from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { createProviders, renderWithProviders } from "../test/render";
import { handleNotification, useCoreEvents } from "./useCoreEvents";
import { useThreadActions } from "./useThreadActions";

function EventBridge() {
  useCoreEvents();
  return null;
}

describe("useCoreEvents", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings(sampleSettings);
    useThreadStore.getState().reset();
  });

  it("keeps draft caches separate even when thread and project identifiers look alike", () => {
    const { result } = renderHook(useQueryClient, { wrapper: createProviders(createMockIpc()) });
    const targets = [independentTarget, projectTarget(1), projectTarget(2), sessionTarget("1")];
    targets.forEach((target, index) => result.current.setQueryData(queryKeys.draft(target), index));
    targets.forEach((target, index) => {
      expect(result.current.getQueryData(queryKeys.draft(target))).toBe(index);
    });
  });

  it("drops duplicates, resyncs gaps and routes notifications and quit requests", async () => {
    const listeners: Array<(event: CoreEvent) => void> = [];
    let quitListener: (() => void) | null = null;
    const ipc = createMockIpc({
      subscribe: vi.fn(async (handler: (event: CoreEvent) => void) => {
        listeners.push(handler);
        return () => undefined;
      }),
      subscribeQuitRequested: vi.fn(async (handler: () => void) => {
        quitListener = handler;
        return () => undefined;
      }),
      threadResync: vi.fn(async () => makeSnapshot({ seq: 5, title: "Fresh from Codex" })),
    });

    useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 5 }));
    renderWithProviders(<EventBridge />, { ipc });
    await waitFor(() => expect(listeners).toHaveLength(1));
    await waitFor(() => expect(quitListener).not.toBeNull());

    act(() =>
      listeners[0]({
        type: "thread",
        threadId: "thread-1",
        seq: 5,
        event: { type: "titleChanged", title: "Duplicate" },
      }),
    );
    expect(ipc.threadResync).not.toHaveBeenCalled();
    expect(useThreadStore.getState().threads["thread-1"].snapshot.title).toBe(
      "Fix the failing test",
    );

    act(() =>
      listeners[0]({
        type: "thread",
        threadId: "thread-1",
        seq: 8,
        event: { type: "titleChanged", title: "Out of order" },
      }),
    );
    await waitFor(() => expect(ipc.threadResync).toHaveBeenCalledWith("thread-1"));
    await waitFor(() =>
      expect(useThreadStore.getState().threads["thread-1"].snapshot.title).toBe(
        "Fresh from Codex",
      ),
    );

    act(() =>
      listeners[0]({
        type: "notification",
        notification: {
          kind: "turnCompleted",
          threadId: "thread-2",
          title: "Done",
          body: "Finished",
          requestId: null,
        },
      }),
    );
    expect(useAppStore.getState().unreadThreads["thread-2"]).toBe(true);

    act(() => quitListener?.());
    expect(useAppStore.getState().quitPromptOpen).toBe(true);
    expect(useAppStore.getState().quitPromptAction).toBe("quit");
  });

  it("invalidates only the affected project and recovers a background replica without navigating", async () => {
    let emit!: (event: CoreEvent) => void;
    const ipc = createMockIpc({
      subscribe: async (listener) => {
        emit = listener;
        return () => undefined;
      },
      threadOpen: vi.fn(async () => makeSnapshot({ seq: 5 })),
    });
    useAppStore.getState().setActiveThreadId("elsewhere", 2);
    const { result } = renderHook(() => {
      useCoreEvents();
      return useQueryClient();
    }, { wrapper: createProviders(ipc) });
    const queryClient = result.current;
    queryClient.setQueryData(queryKeys.sessions(sessionScope(1)), []);
    queryClient.setQueryData(queryKeys.sessions(sessionScope(2)), []);
    queryClient.setQueryData(queryKeys.sessions(sessionScope(null)), []);
    act(() => emit({ type: "sessionsChanged", scope: sessionScope(1) }));
    expect(queryClient.getQueryState(queryKeys.sessions(sessionScope(null)))?.isInvalidated).toBe(false);
    act(() => emit({ type: "sessionsChanged", scope: sessionScope(null) }));
    expect(queryClient.getQueryState(queryKeys.sessions(sessionScope(null)))?.isInvalidated).toBe(true);
    expect(queryClient.getQueryState(queryKeys.sessions(sessionScope(1)))?.isInvalidated).toBe(true);
    expect(queryClient.getQueryState(queryKeys.sessions(sessionScope(2)))?.isInvalidated).toBe(false);
    await act(async () => emit({
      type: "thread",
      threadId: "thread-1",
      seq: 5,
      event: { type: "titleChanged", title: "Background" },
    }));
    expect(ipc.threadOpen).toHaveBeenCalledWith("thread-1");
    expect(useThreadStore.getState().threads["thread-1"].snapshot.seq).toBe(5);
    expect(useAppStore.getState().activeThreadId).toBe("elsewhere");
    expect(ipc.settingsUpdate).not.toHaveBeenCalled();
  });

  it.each([true, false])("refreshes an external archive once with a replica present = %s", (live) => {
    let emit!: (event: CoreEvent) => void;
    const ipc = createMockIpc({
      subscribe: async (listener) => { emit = listener; return () => undefined; },
    });
    if (live) useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 1 }));
    const { result } = renderHook(() => {
      useCoreEvents();
      return useQueryClient();
    }, { wrapper: createProviders(ipc) });
    const invalidate = vi.spyOn(result.current, "invalidateQueries");
    const scope = sessionScope(1);
    act(() => {
      emit({ type: "thread", threadId: "thread-1", seq: 2, event: { type: "archivedChanged", archived: true } });
      emit({ type: "sessionsChanged", scope });
    });
    expect(invalidate).toHaveBeenCalledExactlyOnceWith({ queryKey: queryKeys.sessions(scope) });
    expect(useThreadStore.getState().threads["thread-1"]?.snapshot.seq).toBe(live ? 2 : undefined);
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    expect(ipc.threadResync).not.toHaveBeenCalled();
  });

  it("keeps a newer snapshot and subsequent events when a pending resync fails", async () => {
    let emit!: (event: CoreEvent) => void;
    let fail!: (error: Error) => void;
    const pending = new Promise<ThreadSnapshot>((_, reject) => { fail = reject; });
    const ipc = createMockIpc({
      subscribe: async (listener) => {
        emit = listener;
        return () => undefined;
      },
      threadResync: vi.fn(() => pending),
    });
    const threadId = "thread-1";
    useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 1, status: "running" }));
    renderHook(useCoreEvents, { wrapper: createProviders(ipc) });

    act(() => emit({
      type: "thread", threadId, seq: 3, event: { type: "titleChanged", title: "Missed" },
    }));
    expect(ipc.threadResync).toHaveBeenCalledWith(threadId);
    act(() => {
      emit({
        type: "thread", threadId, seq: 4,
        event: { type: "snapshot", snapshot: makeSnapshot({ seq: 4, status: "idle" }) },
      });
      emit({
        type: "thread", threadId, seq: 5, event: { type: "titleChanged", title: "Done" },
      });
    });
    await act(async () => fail(new Error("Disconnected")));
    expect(useThreadStore.getState().threads[threadId]).toMatchObject({
      snapshot: { seq: 5, status: "idle", title: "Done" },
      needsResync: false,
      lastError: null,
    });
    expect(ipc.threadResync).toHaveBeenCalledTimes(1);
  });

  it("keeps a gap visible on failure and replays pending events after a retry", async () => {
    let emit!: (event: CoreEvent) => void;
    const ipc = createMockIpc({
      subscribe: async (listener) => {
        emit = listener;
        return () => undefined;
      },
      threadResync: vi.fn(async () => makeSnapshot({ seq: 2 }))
        .mockRejectedValueOnce({ code: "codex.unavailable", message: "Disconnected" }),
    });
    const threadId = "thread-1";
    useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 1 }));
    renderHook(useCoreEvents, { wrapper: createProviders(ipc) });
    await act(async () => emit({
      type: "thread", threadId, seq: 3, event: { type: "titleChanged", title: "Recovered" },
    }));
    expect(useThreadStore.getState().threads[threadId]).toMatchObject({
      snapshot: { seq: 1 }, needsResync: true, lastError: "Disconnected",
    });
    expect(ipc.threadResync).toHaveBeenCalledTimes(1);

    await act(async () => emit({
      type: "thread", threadId, seq: 4, event: { type: "notice", message: "Ready", willRetry: false },
    }));
    expect(ipc.threadResync).toHaveBeenCalledTimes(2);
    expect(useThreadStore.getState().threads[threadId]).toMatchObject({
      snapshot: { seq: 4, title: "Recovered" },
      notice: { message: "Ready", willRetry: false },
      needsResync: false,
      lastError: null,
    });
  });

  it("keeps goal progress when the set-goal reply arrives after newer events", async () => {
    let emit!: (event: CoreEvent) => void;
    let finish!: (goal: ThreadGoal) => void;
    const pending = new Promise<ThreadGoal>((resolve) => { finish = resolve; });
    const ipc = createMockIpc({
      subscribe: async (listener) => {
        emit = listener;
        return () => undefined;
      },
      threadSetGoal: () => pending,
    });
    const threadId = "thread-1";
    useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 1 }));
    const { result } = renderHook(() => {
      useCoreEvents();
      return useThreadActions();
    }, { wrapper: createProviders(ipc) });
    const request = result.current.setGoal(threadId, "Review");
    const goal: ThreadGoal = {
      threadId, objective: "Review", status: "active", tokensUsed: 0,
      createdAt: 1, updatedAt: 1, timeUsedSeconds: 0, tokenBudget: null,
    };
    const completed = { ...goal, status: "complete", tokensUsed: 15, updatedAt: 2 };
    act(() => {
      emit({ type: "thread", threadId, seq: 2, event: { type: "goalChanged", goal } });
      emit({
        type: "thread", threadId, seq: 3, event: { type: "goalChanged", goal: completed },
      });
    });
    await act(async () => {
      finish(goal);
      await request;
    });
    expect(useThreadStore.getState().threads[threadId].snapshot).toMatchObject({
      seq: 3,
      goal: completed,
    });
  });

  it.each(["turnCompleted", "queueCompleted", "goalCompleted", "turnFailed"] as const)(
    "keeps a focused thread unread after %s until its timeline acknowledges the reply", (kind) => {
      const ipc = createMockIpc();
      useAppStore.getState().setActiveThreadId("thread-1");
      const event = { threadId: "thread-1", title: "Done", body: "Finished", requestId: null };
      handleNotification({ ...event, kind: "approval" }, ipc);
      handleNotification({ ...event, kind: "userInput" }, ipc);
      expect(ipc.readingSave).not.toHaveBeenCalled();
      handleNotification({ ...event, kind }, ipc);
      expect(useAppStore.getState().unreadThreads["thread-1"]).toBe(true);
      expect(ipc.readingSave).toHaveBeenCalledWith("thread-1", expect.objectContaining({ autoUnread: true }));
    },
  );
});
