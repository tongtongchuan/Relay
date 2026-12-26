import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "./appStore";
import { sampleSettings } from "../test/mockIpc";

describe("app store", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    useAppStore.getState().reset();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("syncs sidebar visibility from settings and preserves unread until content is seen", () => {
    const store = useAppStore.getState();
    store.setSettings({ ...sampleSettings, sidebarVisible: false });
    expect(useAppStore.getState().sidebarVisible).toBe(false);
    useAppStore.setState({ unreadThreads: { "thread-1": true } });
    expect(useAppStore.getState().unreadThreads["thread-1"]).toBe(true);
    store.selectThread("thread-1");
    expect(useAppStore.getState().activeThreadId).toBe("thread-1");
    expect(useAppStore.getState().unreadThreads["thread-1"]).toBe(true);
  });

  it("maintains a nested subagent back stack", () => {
    const store = useAppStore.getState();
    store.openSubagent("root", "child-1");
    expect(useAppStore.getState().activeSubagent).toEqual({
      parentThreadId: "root",
      childThreadId: "child-1",
    });
    store.openSubagent("child-1", "child-2");
    expect(useAppStore.getState().activeSubagent?.childThreadId).toBe("child-2");
    store.closeSubagent();
    expect(useAppStore.getState().activeSubagent?.childThreadId).toBe("child-1");
    store.closeSubagent();
    expect(useAppStore.getState().activeSubagent).toBeNull();
  });

  it("replaces the subagent path when opened from a different parent", () => {
    const store = useAppStore.getState();
    store.openSubagent("root-a", "child-a");
    store.openSubagent("root-b", "child-b");
    store.closeSubagent();
    expect(useAppStore.getState().activeSubagent).toBeNull();
  });

  it("shows and automatically dismisses a toast", () => {
    const store = useAppStore.getState();
    store.showToast("Saved", "success", 1000);
    expect(useAppStore.getState().toast?.message).toBe("Saved");
    vi.advanceTimersByTime(1000);
    expect(useAppStore.getState().toast).toBeNull();
  });
});
