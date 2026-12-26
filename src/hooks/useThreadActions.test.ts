import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { projectTarget } from "../lib/conversations";
import type { AppSettings, ThreadSnapshot } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { createProviders } from "../test/render";
import { useThreadActions } from "./useThreadActions";

describe("thread navigation", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useThreadStore.getState().reset();
  });

  it("populates late replicas without undoing navigation to another project", async () => {
    let finish!: (snapshot: ThreadSnapshot) => void;
    const pending = new Promise<ThreadSnapshot>((resolve) => { finish = resolve; });
    const ipc = createMockIpc({ threadStart: () => pending, threadOpen: () => pending });
    const { result } = renderHook(useThreadActions, { wrapper: createProviders(ipc) });
    const starting = result.current.startThread(projectTarget(1), { text: "first", attachments: [] }, 1);
    const opening = result.current.openThread("thread-1");
    act(() => result.current.newThread(2));
    await act(async () => {
      finish(makeSnapshot());
      await Promise.all([starting, opening]);
    });
    expect(useAppStore.getState()).toMatchObject({ activeProjectId: 2, activeThreadId: null });
    expect(useThreadStore.getState().threads["thread-1"]).toBeDefined();
    expect(ipc.settingsUpdate).toHaveBeenCalledExactlyOnceWith({
      lastProjectId: 2, clearLastThread: true,
    });
  });

  it("explains shared file changes only when forking an independent conversation", async () => {
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
    const ipc = createMockIpc();
    vi.mocked(ipc.threadFork).mockResolvedValueOnce(makeSnapshot({ projectId: null, directoryId: 3 }));
    const { result } = renderHook(useThreadActions, { wrapper: createProviders(ipc) });
    await act(async () => { await result.current.forkThread("solo"); });
    expect(useAppStore.getState().toast?.message).toContain("File changes are visible in both");
    await act(async () => { await result.current.forkThread("project"); });
    expect(useAppStore.getState().toast?.message).toBe("Thread forked");
  });

  it("ignores a late options reply after a newer sequenced change", async () => {
    const snapshot = makeSnapshot();
    const store = useThreadStore.getState();
    store.upsertSnapshot(snapshot);
    const ipc = createMockIpc({
      threadSetOptions: async (_, options) => ({ options, seq: 2 }),
    });
    const { result } = renderHook(useThreadActions, { wrapper: createProviders(ipc) });
    const request = result.current.setOptions(snapshot, { planMode: true });
    const options = { ...snapshot.options, model: "newer" };
    store.applyEvent(snapshot.threadId, 2, {
      type: "optionsChanged", options, effectiveModel: "newer", effectiveReasoningEffort: null,
    });
    await request;
    expect(useThreadStore.getState().threads[snapshot.threadId]).toMatchObject({
      snapshot: { seq: 2, options }, expectedSeq: 3,
    });
  });

  it("writes restore targets in selection order across hook instances", async () => {
    let finish!: (settings: AppSettings) => void;
    const pending = new Promise<AppSettings>((resolve) => { finish = resolve; });
    const ipc = createMockIpc();
    vi.mocked(ipc.settingsUpdate).mockReturnValueOnce(pending);
    const { result } = renderHook(() => [useThreadActions(), useThreadActions()], {
      wrapper: createProviders(ipc),
    });
    act(() => {
      result.current[0].selectThread(1, "slow");
      result.current[1].newThread(1);
    });
    await waitFor(() => expect(ipc.settingsUpdate).toHaveBeenCalledTimes(1));
    expect(ipc.settingsUpdate).toHaveBeenCalledWith({ lastProjectId: 1, lastThreadId: "slow" });
    await act(async () => finish({ ...sampleSettings, lastThreadId: "slow" }));
    await waitFor(() => expect(ipc.settingsUpdate).toHaveBeenCalledTimes(2));
    expect(ipc.settingsUpdate).toHaveBeenLastCalledWith({ lastProjectId: 1, clearLastThread: true });
    expect(useAppStore.getState().activeThreadId).toBeNull();
  });

  it("uses the native acknowledgement sequence even when other events come first", async () => {
    const snapshot = makeSnapshot();
    snapshot.options.approvalPreset = "workspaceWrite";
    const store = useThreadStore.getState();
    store.upsertSnapshot(snapshot);
    const ipc = createMockIpc({
      threadSetOptions: async (_, options) => ({ options, seq: 5 }),
    });
    const { result } = renderHook(useThreadActions, { wrapper: createProviders(ipc) });
    await result.current.setOptions(snapshot, { approvalPreset: "readOnly" });
    store.applyEvent(snapshot.threadId, 2, { type: "titleChanged", title: "New title" });
    store.applyEvent(snapshot.threadId, 3, {
      type: "optionsChanged", options: snapshot.options, effectiveModel: "older", effectiveReasoningEffort: null,
    });
    expect(useThreadStore.getState().threads[snapshot.threadId]).toMatchObject({
      expectedSeq: 4,
      snapshot: { title: "New title", options: { approvalPreset: "readOnly" } },
    });
  });

  it("keeps an acknowledged preset when an earlier model event arrives before a plan edit", async () => {
    const snapshot = makeSnapshot();
    snapshot.options.approvalPreset = "workspaceWrite";
    const store = useThreadStore.getState();
    store.upsertSnapshot(snapshot);
    let saved = snapshot.options;
    let seq = snapshot.seq;
    const ipc = createMockIpc({
      threadSetOptions: async (_, options) => {
        saved = options;
        return { options, seq: ++seq };
      },
    });
    const { result } = renderHook(useThreadActions, { wrapper: createProviders(ipc) });
    await result.current.setOptions(snapshot, { model: "gpt-5.2" });
    const first = { ...saved };
    await result.current.setOptions(snapshot, { approvalPreset: "readOnly" });
    expect(saved.approvalPreset).toBe("readOnly");

    // Replies and events travel independently. Only the first event has arrived.
    store.applyEvent(snapshot.threadId, snapshot.seq + 1, {
      type: "optionsChanged", options: first, effectiveModel: first.model, effectiveReasoningEffort: null,
    });
    await result.current.setOptions(snapshot, { planMode: true });
    expect(saved).toMatchObject({ approvalPreset: "readOnly", planMode: true });
  });

  it("keeps the confirmed preset across an intervening title event", async () => {
    const snapshot = makeSnapshot();
    snapshot.options.approvalPreset = "workspaceWrite";
    const store = useThreadStore.getState();
    store.upsertSnapshot(snapshot);
    let seq = 2; // The title occupies sequence 2.
    const ipc = createMockIpc({
      threadSetOptions: async (_, options) => ({ options, seq: ++seq }),
    });
    const { result } = renderHook(useThreadActions, { wrapper: createProviders(ipc) });
    await result.current.setOptions(snapshot, { model: "gpt-5.2" });
    await result.current.setOptions(snapshot, { approvalPreset: "readOnly" });
    store.applyEvent(snapshot.threadId, 2, { type: "titleChanged", title: "Title" });
    store.applyEvent(snapshot.threadId, 3, {
      type: "optionsChanged", options: { ...snapshot.options, model: "gpt-5.2" },
      effectiveModel: "gpt-5.2", effectiveReasoningEffort: null,
    });
    expect(useThreadStore.getState().threads[snapshot.threadId].snapshot.options.approvalPreset)
      .toBe("readOnly");
  });
});
