import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { projectTarget, sessionScope } from "../lib/conversations";
import type { CodexDefaults, ConversationTarget, RelayIpc, SessionSummary, ThreadSnapshot, TimelineItem } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import {
  createMockIpc,
  makeProject,
  makeSession,
  makeSessionSummary,
  makeSnapshot,
  sampleModels,
  sampleProject,
  sampleSettings,
} from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { gate } from "../test/workspace";
import { Workspace } from "./Workspace";

function primarySwitchIpc(snapshot?: ThreadSnapshot) {
  const mainFolder = { id: "f-main", projectId: 1, path: "/repo/main" };
  const extraFolder = { id: "f-extra", projectId: 1, path: "/repo/extra" };
  let revision = 1;
  let current = {
    ...makeProject(1, "Demo", "/repo/main"),
    primaryFolderId: "f-main",
    folderRevision: 1,
    folders: [mainFolder, extraFolder],
  };
  const baseModel = sampleModels[0];
  const models = [
    { ...baseModel, id: "model-a", model: "model-a", displayName: "Model A", supportsImages: false, defaultReasoningEffort: "low", isDefault: true },
    { ...baseModel, id: "model-b", model: "model-b", displayName: "Model B", supportsImages: true, defaultReasoningEffort: "high", isDefault: false },
  ];
  return createMockIpc({
    projectsList: vi.fn<RelayIpc["projectsList"]>(async () => [current]),
    sessionsList: vi.fn(async () => snapshot ? [makeSessionSummary()] : []),
    threadOpen: vi.fn(async () => snapshot ?? makeSnapshot()),
    modelsList: vi.fn(async () => models),
    resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () => ({
      scope: { kind: "project", projectId: 1 },
      cwd: current.folders.find((folder) => folder.id === current.primaryFolderId)!.path,
      roots: current.folders.map((folder) => folder.path),
      availableRoots: current.folders.map((folder) => folder.path),
      unavailableRoots: [],
      folderRevision: current.folderRevision,
      directory: null,
    })),
    codexDefaults: vi.fn<RelayIpc["codexDefaults"]>(async () => revision === 1
      ? { model: "model-a", thinking: "low", approvalPreset: "readOnly" }
      : { model: "model-b", thinking: "high", approvalPreset: "fullAccess" }),
    projectsUpdateSettings: vi.fn<RelayIpc["projectsUpdateSettings"]>(async (update) => {
      revision = update.expectedFolderRevision + 1;
      const folders = update.folders.map((folder, index) => ({
        id: folder.id ?? `new-${index}`,
        projectId: 1,
        path: folder.path,
      }));
      const primaryIndex = update.folders.findIndex((folder) => folder.primary);
      current = {
        ...current,
        displayName: update.displayName,
        primaryFolderId: folders[primaryIndex]!.id,
        folderRevision: revision,
        folders,
      };
      return current;
    }),
  });
}

async function switchPrimary() {
  fireEvent.click(screen.getByRole("button", { name: "Project actions" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "Project settings" }));
  const dialog = await screen.findByRole("dialog", { name: "Project settings" });
  fireEvent.click(within(dialog).getByRole("radio", { name: "Make /repo/extra the primary folder" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
}

describe("Workspace", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useThreadStore.getState().reset();
    useAppStore.getState().setSettings(sampleSettings);
  });

  it("lets the user cancel or restore a specific project with a shared primary folder", async () => {
    const path = "/shared";
    const restored = makeProject(2, "Notes", path);
    const candidates = [
      { id: 3, displayName: "Notes", removedAt: 2_000 },
      { id: 2, displayName: "Notes", removedAt: 1_000 },
    ];
    const ipc = createMockIpc({
      dialogPickDirectory: vi.fn(async () => path),
      projectsList: vi.fn<RelayIpc["projectsList"]>()
        .mockResolvedValueOnce([sampleProject])
        .mockResolvedValue([sampleProject, restored]),
      projectsAdd: vi.fn<RelayIpc["projectsAdd"]>()
        .mockResolvedValueOnce({ kind: "chooseRestore", candidates })
        .mockResolvedValueOnce({ kind: "chooseRestore", candidates })
        .mockResolvedValueOnce({ kind: "added", project: restored }),
    });
    renderWithProviders(<Workspace />, { ipc });
    await screen.findByRole("textbox", { name: "Message Codex…" });
    const add = screen.getByRole("button", { name: "Add project" });
    fireEvent.click(add);
    const dialog = await screen.findByRole("dialog", { name: "Restore a project" });
    expect(ipc.projectsAdd).toHaveBeenCalledWith(path, null);
    expect(within(dialog).getByText(path)).toBeVisible();
    expect(within(dialog).getByRole("button", { name: /Notes · #3/ })).toBeEnabled();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(ipc.projectsAdd).toHaveBeenCalledTimes(1);
    expect(ipc.projectsList).toHaveBeenCalledTimes(1);
    expect(ipc.settingsUpdate).not.toHaveBeenCalled();
    expect(useAppStore.getState().activeProjectId).toBe(sampleProject.id);

    fireEvent.click(add);
    fireEvent.click(await screen.findByRole("button", { name: /Notes · #2/ }));
    await waitFor(() => expect(useAppStore.getState().activeProjectId).toBe(restored.id));
    expect(ipc.projectsAdd).toHaveBeenLastCalledWith(path, restored.id);
    expect(ipc.dialogPickDirectory).toHaveBeenCalledTimes(2);
    expect(ipc.projectsList).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("does not show another project's defaults or block sending when config cannot be read", async () => {
    const ipc = createMockIpc({
      projectsList: async () => [sampleProject, makeProject(2, "Other")],
      sessionsList: async () => [],
      codexDefaults: vi.fn(async (target: ConversationTarget) => {
        if (target.kind === "newProject" && target.projectId === 2) throw new Error("config/read unavailable");
        return { model: "custom", thinking: "xhigh", approvalPreset: null };
      }),
    });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByRole("button", { name: "Model, custom" })).toBeEnabled();
    expect(ipc.codexDefaults).toHaveBeenCalledWith(projectTarget(1));
    act(() => useAppStore.getState().selectProject(2));
    await waitFor(() => expect(ipc.codexDefaults).toHaveBeenCalledWith(projectTarget(2)));
    await waitFor(() => expect(screen.getByRole("button", { name: "Model, Codex default" })).toBeEnabled());
    expect(screen.getByRole("button", { name: "Thinking level, Codex default" })).toBeEnabled();
    fireEvent.change(screen.getByRole("textbox", { name: "Message Codex…" }), { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(2), { text: "first", attachments: [] }, expect.any(Number)));
  });

  it("keeps a newer project draft when an earlier editor's first send fails", async () => {
    let reject!: (error: Error) => void;
    const start = new Promise<ReturnType<typeof makeSnapshot>>((_, fail) => { reject = fail; });
    const ipc = createMockIpc({
      projectsList: async () => [sampleProject, makeProject(2, "Second")],
      sessionsList: async () => [],
      threadStart: vi.fn(() => start),
    });
    const select = (id: number) => act(() => useAppStore.getState().selectProject(id));
    select(1);
    renderWithProviders(<Workspace />, { ipc });
    const editor = () => screen.findByRole("textbox", { name: "Message Codex…" });
    const input = await editor();
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [] }, expect.any(Number)));

    select(2);
    select(1);
    fireEvent.change(await editor(), { target: { value: "newer" } });
    select(2);
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "newer", attachments: [] }));
    await act(async () => reject(new Error("first rejected")));
    expect(ipc.draftsSave).toHaveBeenLastCalledWith(projectTarget(1), { text: "newer", attachments: [] });
  });

  it("holds a restored draft with images while the models are loading", async () => {
    let known!: (models: typeof sampleModels) => void;
    const loading = new Promise<typeof sampleModels>((resolve) => { known = resolve; });
    const attachments = [{ id: "1", name: "one.png", path: "/tmp/one.png", mimeType: "image/png" }];
    const ipc = createMockIpc({
      sessionsList: async () => [],
      draftsGet: async () => ({ target: projectTarget(1), revision: 1, input: { text: "look", attachments }, updatedAt: 1 }),
      modelsList: () => loading,
    });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByText("one.png")).toBeInTheDocument();
    const editor = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.keyDown(editor, { key: "Enter" });
    expect(await screen.findByRole("status")).toHaveTextContent("Checking whether the model reads images");
    expect(ipc.threadStart).not.toHaveBeenCalled();

    await act(async () => known(sampleModels));
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
    fireEvent.keyDown(editor, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledTimes(1));
  });

  it("holds a restored draft with images while the project's configuration is loading", async () => {
    const textOnly = { ...sampleModels[0], id: "text", model: "text", isDefault: false, supportsImages: false };
    let known!: (defaults: CodexDefaults) => void;
    const loading = new Promise<CodexDefaults>((resolve) => { known = resolve; });
    const attachments = [{ id: "1", name: "one.png", path: "/tmp/one.png", mimeType: "image/png" }];
    const ipc = createMockIpc({
      sessionsList: async () => [],
      draftsGet: async () => ({ target: projectTarget(1), revision: 1, input: { text: "look", attachments }, updatedAt: 1 }),
      modelsList: async () => [...sampleModels, textOnly],
      codexDefaults: () => loading,
    });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByText("one.png")).toBeInTheDocument();
    expect(await screen.findByRole("status")).toHaveTextContent("Checking whether the model reads images");
    await act(async () => { fireEvent.keyDown(screen.getByRole("textbox", { name: "Message Codex…" }), { key: "Enter" }); });
    expect(ipc.threadStart).not.toHaveBeenCalled();

    await act(async () => known({ model: "text", thinking: null, approvalPreset: null }));
    expect(await screen.findByRole("alert")).toHaveTextContent("This model cannot read images");
  });

  it("opens the selected thread once and renders its timeline", async () => {
    const snapshot = makeSnapshot({
      threadId: "thread-1",
      title: "Opened thread",
      items: [
        {
          id: "u1",
          turnId: "t1",
          createdAt: 1,
          kind: { type: "userMessage", text: "Hello timeline", attachments: [] },
        },
      ],
    });
    const ipc = createMockIpc({
      sessionsList: vi.fn(async () => [
        makeSessionSummary({
          session: { ...makeSessionSummary().session, threadId: "thread-1" },
          title: "Opened thread",
        }),
      ]),
      threadOpen: vi.fn(async () => snapshot),
    });
    useAppStore.setState({ activeProjectId: 1, activeThreadId: "thread-1" });
    renderWithProviders(<Workspace />, { ipc });

    expect(await screen.findByText("Hello timeline")).toBeInTheDocument();
    expect(await screen.findByRole("textbox", { name: "Message Codex…" })).toBeInTheDocument();
    expect(ipc.threadOpen).toHaveBeenCalledWith("thread-1");
    await waitFor(() => expect(ipc.threadOpen).toHaveBeenCalledTimes(1));
  });

  it("persists layout changes together and reveals a pinned notification in its owning project", async () => {
    let notify!: (threadId: string) => void;
    const session = makeSession({ pinOrder: 1 });
    const ipc = createMockIpc({
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsGet: async () => session,
      sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ session, title: "Pinned work" })] : [],
    });
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findAllByText("Pinned work")).toHaveLength(2);
    fireEvent.keyDown(screen.getByRole("separator", { name: "Resize sidebar" }), { key: "ArrowRight" });
    fireEvent.click(screen.getByRole("button", { name: "Pinned" }));
    fireEvent.click(screen.getByRole("button", { name: "Collapse project" }));
    const layout = { ...sampleSettings.sidebarLayout, width: 284, pinnedCollapsed: true, collapsedProjects: [1] };
    await waitFor(() => expect(ipc.settingsUpdate).toHaveBeenCalledWith({ sidebarLayout: layout }));
    expect(screen.queryByText("Pinned work")).toBeNull();
    act(() => notify(session.threadId));
    expect(await screen.findByRole("button", { current: "page" })).toHaveTextContent("Pinned work");
    expect(useAppStore.getState().activeProjectId).toBe(1);
    expect(useAppStore.getState().sidebarLayout).toEqual({ ...layout, pinnedCollapsed: false });
    expect(ipc.threadOpen).toHaveBeenCalledTimes(1);
  });

  it("pins through IPC and bulk restores without opening or sending the archived conversation", async () => {
    let session = makeSession();
    const ipc = createMockIpc({
      sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ session, title: "Report" })] : [],
      sidebarChange: vi.fn<RelayIpc["sidebarChange"]>(async (change) => {
        if (change.kind === "pin") session = { ...session, pinOrder: change.pinned ? 1 : null };
      }),
      threadArchive: vi.fn(async () => {
        session = { ...session, pinOrder: null, archivedAt: 1000, codexArchivePending: true };
        return session;
      }),
      threadUnarchive: vi.fn(async () => {
        session = { ...session, archivedAt: null, codexArchivePending: false };
        return session;
      }),
    });
    renderWithProviders(<Workspace />, { ipc });
    fireEvent.click(await screen.findByRole("button", { name: "Thread actions" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Pin" }));
    await waitFor(() => expect(screen.getAllByText("Report")).toHaveLength(2));
    expect(ipc.sidebarChange).toHaveBeenCalledWith({ kind: "pin", threadId: session.threadId, pinned: true });
    fireEvent.click(screen.getAllByRole("button", { name: "Thread actions" })[0]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Archive" }));
    fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
    expect(screen.getByText("Archive sync pending")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Report" }));
    fireEvent.click(screen.getByRole("button", { name: "Unarchive" }));
    expect(await screen.findByText("1 of 1 updated")).toBeVisible();
    expect(screen.getAllByText("Report")).toHaveLength(1);
    expect(ipc.threadUnarchive).toHaveBeenCalledWith(session.threadId);
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    expect(ipc.threadStart).not.toHaveBeenCalled();
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  });

  it("shows the full archived timeline and only opens a live thread after an explicit restore", async () => {
    const summary = makeSessionSummary({ title: "Saved notes", preview: "An earlier discussion" });
    const archived = { ...summary, session: { ...summary.session, archivedAt: 1000 } };
    let current: SessionSummary = archived;
    const history: TimelineItem[] = [
      { id: "u1", turnId: "t1", createdAt: 1, kind: { type: "userMessage", text: "Start here", attachments: [] } },
      { id: "a1", turnId: "t1", createdAt: 2, kind: { type: "assistantMessage", text: "[First answer](https://example.org/notes)" } },
      { id: "u2", turnId: "t2", createdAt: 3, kind: { type: "userMessage", text: "Run the tests", attachments: [] } },
      {
        id: "cmd", turnId: "t2", createdAt: 4,
        kind: {
          type: "commandExecution", command: "pnpm test", cwd: "/project", status: "completed",
          output: "Success", exitCode: 0, durationMs: 123,
        },
      },
      { id: "a2", turnId: "t2", createdAt: 5, kind: { type: "assistantMessage", text: "Last answer" } },
    ];
    const ipc = createMockIpc({
      sessionsList: vi.fn(async () => [current]),
      threadReadArchived: vi.fn(async () => ({ items: history, turns: [] })),
      threadUnarchive: vi.fn(async () => { current = summary; return summary.session; }),
    });
    useAppStore.setState({ activeProjectId: 1, sidebarLayout: { ...sampleSettings.sidebarLayout, collapsedProjects: [1] } });
    renderWithProviders(<Workspace />, { ipc });

    fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
    fireEvent.click(screen.getByRole("button", { name: /Saved notes/ }));
    expect(await screen.findByText("Last answer")).toBeVisible();
    expect(screen.getByText("Start here")).toBeVisible();
    fireEvent.click(screen.getByRole("link", { name: "First answer" }));
    expect(ipc.shellOpenUrl).toHaveBeenCalledWith("https://example.org/notes");
    expect(screen.queryByText("An earlier discussion")).toBeNull();
    expect(screen.getByText("Archived · Read only")).toBeVisible();
    expect(screen.queryByRole("textbox", { name: "Message Codex…" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Send" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /pnpm test/ }));
    expect(screen.getByText("Success")).toBeVisible();
    expect(ipc.threadReadArchived).toHaveBeenCalledWith("thread-1");
    expect(ipc.threadUnarchive).not.toHaveBeenCalled();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    expect(useThreadStore.getState().threads["thread-1"]).toBeUndefined();
    fireEvent.click(screen.getByRole("button", { name: "Unarchive" }));
    await waitFor(() => expect(ipc.threadOpen).toHaveBeenCalledWith("thread-1"));
    expect(ipc.threadUnarchive).toHaveBeenCalledWith("thread-1");
    expect(await screen.findByRole("textbox", { name: "Message Codex…" })).toBeVisible();
    expect(screen.getByRole("button", { current: "page" })).toHaveTextContent("Saved notes");
    expect(screen.queryByRole("region", { name: "Archived" })).toBeNull();
  });

  it("keeps an archive read-only during failure and retry even with a stale live snapshot", async () => {
    const summary = makeSessionSummary({ title: "Read later" });
    const archived = { ...summary, session: { ...summary.session, archivedAt: 1000 } };
    const ipc = createMockIpc({
      sessionsList: vi.fn(async () => [archived]),
      threadReadArchived: vi.fn<RelayIpc["threadReadArchived"]>()
        .mockRejectedValueOnce(new Error("Read failed"))
        .mockResolvedValueOnce({ items: [], turns: [] }),
    });
    useThreadStore.getState().upsertSnapshot(makeSnapshot());
    useAppStore.setState({ activeProjectId: 1 });
    renderWithProviders(<Workspace />, { ipc });

    fireEvent.click(await screen.findByRole("button", { name: "Archived 1" }));
    fireEvent.click(screen.getByRole("button", { name: /Read later/ }));
    expect(await screen.findByText("Read failed")).toBeVisible();
    expect(screen.queryByRole("textbox", { name: "Message Codex…" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("This archive has no messages.")).toBeVisible();
    expect(ipc.threadReadArchived).toHaveBeenCalledTimes(2);
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    expect(ipc.threadUnarchive).not.toHaveBeenCalled();
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  });

  it("opens subagents as a read-only timeline with no composer", async () => {
    const ipc = createMockIpc({
      subagentOpen: vi.fn(async () =>
        makeSnapshot({
          threadId: "child-1",
          parentThreadId: "thread-1",
          readOnly: true,
          title: "Subagent",
          items: [
            {
              id: "a1",
              turnId: "t1",
              createdAt: 1,
              kind: { type: "assistantMessage", text: "Subagent result" },
            },
          ],
        }),
      ),
    });
    useThreadStore.getState().upsertSnapshot(makeSnapshot({ threadId: "thread-1", items: [{
      id: "task", turnId: "t", createdAt: 1,
      kind: { type: "subAgentActivity", childThreadId: "child-1", tool: "spawnAgent", prompt: "Inspect tests",
        model: null, reasoningEffort: null, status: "completed",
        agents: [{ threadId: "child-1", name: "Tester", message: "Nothing to fix", status: "completed" }] },
    }] }));
    useAppStore.setState({
      activeProjectId: 1,
      activeThreadId: "thread-1",
      activeSubagent: { parentThreadId: "thread-1", childThreadId: "child-1" },
    });
    renderWithProviders(<Workspace />, { ipc });

    expect(await screen.findByText("Subagent result")).toBeInTheDocument();
    expect(screen.getByText("Read-only subagent")).toBeInTheDocument();
    expect(screen.getByText("Tester · completed")).toBeVisible();
    expect(screen.getByText(/Inspect tests/)).toBeVisible();
    expect(screen.getByText("Nothing to fix")).toBeVisible();
    expect(screen.queryByRole("textbox", { name: "Message Codex…" })).not.toBeInTheDocument();
    expect(ipc.subagentOpen).toHaveBeenCalledWith("thread-1", "child-1");
  });

  it("keeps one open-thread subscription and resolves clicks that arrive before sessions load", async () => {
    let openThreadListener: ((threadId: string) => void) | null = null;
    let resolveSessions: ((sessions: SessionSummary[]) => void) | null = null;
    const ipc = createMockIpc({
      sessionsList: vi.fn(
        () =>
          new Promise<SessionSummary[]>((resolve) => {
            resolveSessions = resolve;
          }),
      ),
      subscribeOpenThread: vi.fn(async (listener: (threadId: string) => void) => {
        openThreadListener = listener;
        return () => undefined;
      }),
    });
    useAppStore.setState({ activeProjectId: 1 });
    renderWithProviders(<Workspace />, { ipc });

    await waitFor(() => expect(openThreadListener).not.toBeNull());
    await waitFor(() => expect(ipc.sessionsList).toHaveBeenCalled());
    act(() => openThreadListener?.("thread-1"));

    const summary = makeSessionSummary({
      session: { ...makeSessionSummary().session, threadId: "thread-1" },
    });
    await act(async () => {
      resolveSessions?.([summary]);
    });

    await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("thread-1"));
    expect(ipc.subscribeOpenThread).toHaveBeenCalledTimes(1);
  });

  it("previews an archived notification before the list loads and keeps it read-only on list failure", async () => {
    const list = gate();
    let notify!: (threadId: string) => void;
    const session = makeSession({ archivedAt: 123 });
    const ipc = createMockIpc({
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsGet: async () => session,
      sessionsList: vi.fn(async () => { await list.wait; throw new Error("List failed"); }),
    });
    renderWithProviders(<Workspace />, { ipc });
    await waitFor(() => expect(ipc.sessionsList).toHaveBeenCalled());
    act(() => notify(session.threadId));
    expect(await screen.findByText("Archived · Read only")).toBeVisible();
    expect(ipc.threadReadArchived).toHaveBeenCalledWith(session.threadId);
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    await act(async () => list.release());
    expect(await screen.findByText("This archive has no messages.")).toBeVisible();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
  });

  it("does not reopen an archive when an older live list finishes after the notification", async () => {
    const older = gate();
    let notify!: (threadId: string) => void;
    const session = makeSession({ archivedAt: 123 });
    const ipc = createMockIpc({
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsGet: async () => session,
      sessionsList: vi.fn<RelayIpc["sessionsList"]>()
        .mockImplementationOnce(async () => { await older.wait; return [makeSessionSummary()]; })
        .mockResolvedValue([makeSessionSummary({ session, title: "Now archived" })]),
    });
    renderWithProviders(<Workspace />, { ipc });
    await waitFor(() => expect(ipc.sessionsList).toHaveBeenCalled());
    act(() => notify(session.threadId));
    expect(await screen.findByText("Archived · Read only")).toBeVisible();
    await act(async () => older.release());
    expect(await screen.findByRole("heading", { name: "Now archived" })).toBeVisible();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
  });

  it("uses the notification's archive state even when a cached summary still looks live", async () => {
    let notify!: (threadId: string) => void;
    const summary = makeSessionSummary({ title: "Previously live" });
    const ipc = createMockIpc({
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsList: async () => [summary],
      sessionsGet: async () => ({ ...summary.session, archivedAt: 123 }),
    });
    renderWithProviders(<Workspace />, { ipc });
    await screen.findByText("Previously live");
    act(() => notify(summary.session.threadId));
    expect(await screen.findByText("Archived · Read only")).toBeVisible();
    expect(screen.getByRole("heading", { name: "Previously live" })).toBeVisible();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
  });

  it("routes a missing independent notification to cleanup while its title loads", async () => {
    const list = gate();
    let notify!: (threadId: string) => void;
    const session = makeSession({ threadId: "gone", projectId: null, directoryId: 3, missing: true });
    const ipc = createMockIpc({
      projectsList: async () => [],
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsGet: async () => session,
      sessionsList: async () => {
        await list.wait;
        return [makeSessionSummary({ session, title: "Removed in Codex" })];
      },
    });
    renderWithProviders(<Workspace />, { ipc });
    await waitFor(() => expect(notify).toBeDefined());
    act(() => notify(session.threadId));
    expect(await within(screen.getByRole("main")).findByRole("button", { name: "Clean up record" })).toBeVisible();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    await act(async () => list.release());
    expect(await screen.findByRole("heading", { name: "Removed in Codex" })).toBeVisible();
    expect(ipc.threadReadArchived).not.toHaveBeenCalled();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
  });

  it("resolves independent notifications by thread id and clears the previous project", async () => {
    let notify!: (threadId: string) => void;
    const session = makeSession({ threadId: "solo", projectId: null, directoryId: 3 });
    const ipc = createMockIpc({
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsGet: vi.fn(async () => session),
      sessionsList: vi.fn(async (scope) => scope.kind === "independent" ? [makeSessionSummary({ session })] : []),
      threadOpen: vi.fn(async () => makeSnapshot({ threadId: "solo", projectId: null, directoryId: 3 })),
    });
    useAppStore.getState().selectProject(1);
    renderWithProviders(<Workspace />, { ipc });
    await screen.findByRole("textbox", { name: "Message Codex…" });
    act(() => notify("solo"));
    await waitFor(() => expect(ipc.threadOpen).toHaveBeenCalledWith("solo"));
    expect(ipc.sessionsGet).toHaveBeenCalledWith("solo");
    expect(ipc.sessionsList).toHaveBeenCalledWith(sessionScope(null), true);
    expect(useAppStore.getState()).toMatchObject({ activeProjectId: null, activeThreadId: "solo" });
    expect(ipc.settingsUpdate).toHaveBeenCalledWith({ clearLastProject: true, lastThreadId: "solo" });
  });

  it("does not let startup win a notification lookup or a late lookup undo user navigation", async () => {
    const projects = gate();
    const lookup = gate();
    const late = gate();
    let notify!: (threadId: string) => void;
    const ipc = createMockIpc({
      projectsList: async () => { await projects.wait; return [sampleProject]; },
      subscribeOpenThread: async (handler) => { notify = handler; return () => undefined; },
      sessionsGet: async (threadId) => {
        await (threadId === "solo" ? lookup : late).wait;
        return makeSession({ threadId, projectId: null, directoryId: 3 });
      },
      threadOpen: async (threadId) => makeSnapshot({ threadId, projectId: null, directoryId: 3 }),
    });
    renderWithProviders(<Workspace />, { ipc });
    await waitFor(() => expect(notify).toBeDefined());
    act(() => notify("solo"));
    await act(async () => projects.release());
    await screen.findByText(sampleProject.displayName);
    await act(async () => lookup.release());
    await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("solo"));
    act(() => notify("other"));
    act(() => useAppStore.getState().selectProject(1));
    await act(async () => late.release());
    expect(useAppStore.getState()).toMatchObject({ activeProjectId: 1, activeThreadId: null });
  });

  it("restores an existing independent session with no projects", async () => {
    const session = makeSession({ threadId: "solo", projectId: null, directoryId: 4 });
    const ipc = createMockIpc({
      projectsList: async () => [],
      sessionsList: vi.fn(async () => [makeSessionSummary({ session })]),
      threadOpen: vi.fn(async () => makeSnapshot({ threadId: "solo", projectId: null, directoryId: 4 })),
    });
    useAppStore.getState().setSettings({ ...sampleSettings, lastThreadId: "solo" });
    renderWithProviders(<Workspace />, { ipc });
    await screen.findByRole("textbox", { name: "Message Codex…" });
    expect(ipc.sessionsList).toHaveBeenCalledWith(sessionScope(null), true);
    expect(ipc.threadOpen).toHaveBeenCalledWith("solo");
    expect(ipc.draftsGet).toHaveBeenCalledWith({ kind: "session", threadId: "solo" });
  });

  it("keeps a new draft selected when startup history arrives late", async () => {
    let resolveSessions!: (items: SessionSummary[]) => void;
    const pending = new Promise<SessionSummary[]>((resolve) => { resolveSessions = resolve; });
    const ipc = createMockIpc({ sessionsList: vi.fn(() => pending) });
    useAppStore.getState().setSettings({ ...sampleSettings, lastProjectId: 1, lastThreadId: "thread-1" });
    renderWithProviders(<Workspace />, { ipc });
    await waitFor(() => expect(useAppStore.getState().activeProjectId).toBe(1));
    act(() => useAppStore.getState().selectProject(1));
    await act(async () => resolveSessions([makeSessionSummary()]));
    expect(await screen.findByText("Fix the failing test")).toBeVisible();
    expect(useAppStore.getState().activeThreadId).toBeNull();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    expect(ipc.settingsUpdate).not.toHaveBeenCalled();
  });

  it("renders a missing session as cleanup-only without asking Codex to open it", async () => {
    const missing = makeSessionSummary({
      session: {
        ...makeSessionSummary().session,
        threadId: "missing-1",
        missing: true,
      },
      title: "Gone thread",
    });
    const ipc = createMockIpc({
      sessionsList: vi.fn(async () => [missing]),
      threadOpen: vi.fn(async () => makeSnapshot({ threadId: "missing-1" })),
    });
    useAppStore.setState({ activeProjectId: 1 });
    renderWithProviders(<Workspace />, { ipc });

    await waitFor(() => expect(screen.getAllByText("Missing in Codex").length).toBeGreaterThan(0));
    act(() => useAppStore.getState().setActiveThreadId("missing-1"));

    await waitFor(() => expect(screen.getAllByRole("button", { name: "Clean up record" })).toHaveLength(2));
    expect(screen.queryByRole("textbox", { name: "Message Codex…" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /unarchive/i })).not.toBeInTheDocument();
    expect(ipc.threadOpen).not.toHaveBeenCalled();
    fireEvent.click(screen.getAllByRole("button", { name: "Clean up record" })[0]);
    const dialog = await screen.findByRole("dialog");
    await waitFor(() => expect(within(dialog).getByRole("button", { name: "Clean up record" })).toBeEnabled());
    fireEvent.click(within(dialog).getByRole("button", { name: "Clean up record" }));
    await waitFor(() => expect(ipc.threadCleanupMissing).toHaveBeenCalledWith("missing-1"));
    expect(ipc.threadDelete).not.toHaveBeenCalled();
  });

  it("reviews and copies missing-thread inputs and can retain them before cleanup", async () => {
    const session = makeSession({ threadId: "missing", missing: true });
    const ipc = createMockIpc({
      sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ session, title: "Lost" })] : [],
      threadUnsent: async () => [[{
        target: { kind: "session", threadId: "missing" }, revision: 1, updatedAt: 12,
        input: { text: "my draft", attachments: [] },
      }], [{
        id: 1, orderIndex: 1, threadId: "missing", text: "my queue", createdAt: 2,
        deliveryUncertain: false, heldForImages: false,
        attachments: [{ id: "i", path: "/repo/picture.png", name: "picture.png", mimeType: null }],
      }]],
    });
    const copy = vi.fn(async () => undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText: copy }, configurable: true });
    useAppStore.setState({ activeProjectId: 1, activeThreadId: session.threadId });
    renderWithProviders(<Workspace />, { ipc });
    fireEvent.click((await screen.findAllByRole("button", { name: "Clean up record" }))[0]);
    const dialog = within(await screen.findByRole("dialog"));
    expect(await dialog.findByText("my draft")).toBeVisible();
    expect(dialog.getByText(/my queue/)).toHaveTextContent("/repo/picture.png");
    fireEvent.click(dialog.getAllByRole("button", { name: /Copy message/ })[1]);
    expect(copy).toHaveBeenCalledWith("my queue\n\n/repo/picture.png");
    fireEvent.click(dialog.getByRole("button", { name: "Save all to retained drafts" }));
    expect(await dialog.findByText(/Saved. Open a new conversation/)).toBeVisible();
    expect(ipc.recoverUnsent).toHaveBeenCalledExactlyOnceWith("missing");
    expect(ipc.threadCleanupMissing).not.toHaveBeenCalled();
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  });

  it("re-reads Codex defaults after changing the primary folder and keeps explicit draft choices", async () => {
    const ipc = primarySwitchIpc();
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByRole("button", { name: "Model, Model A" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, Low" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Read only" })).toBeEnabled();

    fireEvent.click(screen.getByRole("button", { name: "Model, Model A" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Model B" }));
    fireEvent.click(screen.getByRole("button", { name: "Thinking level, Low" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "High" }));
    fireEvent.click(screen.getByRole("button", { name: "Approval, Read only" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Workspace write" }));
    expect(screen.getByRole("button", { name: "Model, Model B" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Workspace write" })).toBeEnabled();

    const defaultsCalls = vi.mocked(ipc.codexDefaults).mock.calls.length;
    await switchPrimary();
    await waitFor(() =>
      expect(vi.mocked(ipc.codexDefaults).mock.calls.length).toBeGreaterThan(defaultsCalls),
    );
    expect(ipc.projectsUpdateSettings).toHaveBeenCalledWith({
      projectId: 1,
      displayName: "Demo",
      expectedFolderRevision: 1,
      folders: [
        { id: "f-main", path: "/repo/main", primary: false },
        { id: "f-extra", path: "/repo/extra", primary: true },
      ],
    });
    expect(screen.getByRole("button", { name: "Model, Model B" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Workspace write" })).toBeEnabled();
  });

  it("uses newly read Codex defaults after a primary folder change without explicit draft choices", async () => {
    const ipc = primarySwitchIpc();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en", defaultApprovalPreset: "codexDefault" });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByRole("button", { name: "Model, Model A" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, Low" })).toBeEnabled();

    await switchPrimary();
    expect(await screen.findByRole("button", { name: "Model, Model B" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Full access · Codex default" })).toBeEnabled();
  });

  it.each([false, true])("previews idle image support after a primary change (pinned model = %s)", async (pinned) => {
    const snapshot = makeSnapshot({
      folderRevision: 1,
      projectCwd: "/repo/main",
      effectiveModel: "model-a",
      effectiveReasoningEffort: "low",
      options: { ...makeSnapshot().options, model: pinned ? "model-a" : null },
    });
    const ipc = primarySwitchIpc(snapshot);
    useAppStore.setState({ activeProjectId: 1, activeThreadId: "thread-1" });
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByRole("button", { name: "Model, Model A" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Add image" })).toBeDisabled();

    await switchPrimary();
    expect(await screen.findByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    const image = screen.getByRole("button", { name: "Add image" });
    if (pinned) {
      expect(screen.getByRole("button", { name: "Model, Model A" })).toBeEnabled();
      expect(image).toBeDisabled();
    } else {
      expect(screen.getByRole("button", { name: "Model, Model B" })).toBeEnabled();
      expect(image).toBeEnabled();
    }
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  });

  it("keeps the steering model until the running turn ends", async () => {
    const snapshot = makeSnapshot({
      folderRevision: 1,
      projectCwd: "/repo/main",
      effectiveModel: "model-a",
      status: "running",
      activeTurnId: "turn-1",
    });
    const ipc = primarySwitchIpc(snapshot);
    useAppStore.setState({ activeProjectId: 1, activeThreadId: "thread-1" });
    renderWithProviders(<Workspace />, { ipc });
    expect(await screen.findByRole("button", { name: "Model, Model A" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Project actions" }));
    expect(await screen.findByRole("menuitem", { name: "Remove from Relay" })).toBeDisabled();
    fireEvent.click(screen.getByRole("menuitem", { name: "Project settings" }));
    const dialog = within(await screen.findByRole("dialog", { name: "Project settings" }));
    expect(dialog.getByRole("radio", { name: "Make /repo/extra the primary folder" })).toBeDisabled();
    expect(dialog.getByRole("textbox", { name: "Project name" })).toBeEnabled();
    expect(ipc.projectsUpdateSettings).not.toHaveBeenCalled();
    fireEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    act(() => {
      useThreadStore.getState().applyEvent("thread-1", snapshot.seq + 1, {
        type: "statusChanged", status: "idle", activeTurnId: null, error: null,
      });
    });
    await switchPrimary();
    expect(await screen.findByRole("button", { name: "Model, Model B" })).toBeEnabled();
  });

  it.each([false, true])("refreshes the project on conflict without applying the stale form to the newer revision (first refresh fails: %s)", async (refreshFails) => {
    const first = makeProject(1, "Demo", "/repo/main");
    const latest = { ...makeProject(1, "Updated", "/repo/current"), folderRevision: 2 };
    const refresh = gate();
    const list = vi.fn<RelayIpc["projectsList"]>()
      .mockResolvedValueOnce([first])
      .mockImplementationOnce(async () => {
        await refresh.wait;
        if (refreshFails) throw new Error("List unavailable");
        return [latest];
      })
      .mockResolvedValue([latest]);
    const save = vi.fn<RelayIpc["projectsUpdateSettings"]>()
      .mockRejectedValueOnce({ code: "project.conflict", message: "Stale revision" })
      .mockResolvedValueOnce({ ...latest, displayName: "Final", folderRevision: 3 });
    const ipc = createMockIpc({
      projectsList: list,
      projectsUpdateSettings: save,
      sessionsList: async () => [],
      dialogPickDirectory: async () => "/repo/draft",
    });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    const openSettings = async () => {
      fireEvent.click(await screen.findByRole("button", { name: "Project actions" }));
      fireEvent.click(await screen.findByRole("menuitem", { name: "Project settings" }));
      return within(await screen.findByRole("dialog", { name: "Project settings" }));
    };
    const editor = await screen.findByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(editor, { target: { value: "Unsent message" } });
    const form = await openSettings();
    const name = form.getByLabelText("Project name");
    fireEvent.change(name, { target: { value: "My edit" } });
    fireEvent.click(form.getByRole("button", { name: "Add folder" }));
    await form.findByText("/repo/draft");
    fireEvent.click(form.getByRole("button", { name: "Save" }));
    try {
      await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
      expect(form.getByRole("button", { name: "Cancel" })).toBeDisabled();
      fireEvent.submit(name.closest("form")!);
      expect(save).toHaveBeenCalledExactlyOnceWith({
        projectId: 1, displayName: "My edit", expectedFolderRevision: 1,
        folders: [
          { id: first.primaryFolderId, path: "/repo/main", primary: true },
          { id: null, path: "/repo/draft", primary: false },
        ],
      });
    } finally {
      await act(async () => refresh.release());
    }
    if (refreshFails) {
      expect(await form.findByText("Could not load the latest project settings. Retry or cancel without saving.")).toBeVisible();
      expect(name).toHaveValue("My edit");
      expect(form.getByText("/repo/draft")).toBeVisible();
      expect(form.getByRole("button", { name: "Cancel" })).toBeEnabled();
      expect(form.getByRole("button", { name: "Save" })).toBeDisabled();
      fireEvent.submit(name.closest("form")!);
      expect(save).toHaveBeenCalledTimes(1);
      fireEvent.click(form.getByRole("button", { name: "Retry" }));
      await waitFor(() => expect(list).toHaveBeenCalledTimes(3));
      await waitFor(() => expect(form.queryByRole("button", { name: "Retry" })).toBeNull());
      expect(save).toHaveBeenCalledTimes(1);
    }
    await waitFor(() => expect(form.getByRole("button", { name: "Cancel" })).toBeEnabled());
    expect(form.getByRole("alert")).toHaveTextContent(
      "Project folders changed while you were editing. Reopen project settings and try again.",
    );
    expect(name).toHaveValue("My edit");
    expect(form.getByText("/repo/draft")).toBeVisible();
    expect(form.getByText("/repo/main")).toBeVisible();
    expect(form.getByRole("button", { name: "Save" })).toBeDisabled();
    fireEvent.submit(name.closest("form")!);
    expect(save).toHaveBeenCalledTimes(1);
    fireEvent.click(form.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByRole("textbox", { name: "Message Codex…" })).toHaveValue("Unsent message");

    const reopened = await openSettings();
    expect(reopened.getByLabelText("Project name")).toHaveValue("Updated");
    expect(reopened.getByText("/repo/current")).toBeVisible();
    expect(reopened.queryByText("/repo/draft")).toBeNull();
    fireEvent.change(reopened.getByLabelText("Project name"), { target: { value: "Final" } });
    fireEvent.click(reopened.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(save).toHaveBeenCalledTimes(2);
    expect(save).toHaveBeenLastCalledWith({
      projectId: 1, displayName: "Final", expectedFolderRevision: 2,
      folders: [{ id: latest.primaryFolderId, path: "/repo/current", primary: true }],
    });
    expect(ipc.threadStart).not.toHaveBeenCalled();
  });

  it("shows unavailable extra and primary folder notices and opens project settings", async () => {
    const project = {
      ...makeProject(1, "Demo", "/repo/main"),
      primaryFolderId: "f-main",
      folderRevision: 2,
      folders: [
        { id: "f-main", projectId: 1, path: "/repo/main" },
        { id: "f-extra", projectId: 1, path: "/repo/extra" },
      ],
    };
    const ipc = createMockIpc({
      projectsList: vi.fn(async () => [project]),
      sessionsList: vi.fn(async () => []),
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async (target) => target.kind === "newProject"
        ? {
            scope: { kind: "project", projectId: 1 },
            cwd: "/repo/main",
            roots: ["/repo/main", "/repo/extra"],
            availableRoots: ["/repo/main"],
            unavailableRoots: ["/repo/extra"],
            folderRevision: 2,
            directory: null,
          }
        : null),
    });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(
      await screen.findByText(
        "Some project folders are unavailable and won't be used: /repo/extra. Available folders: /repo/main.",
      ),
    ).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Project settings" }));
    expect(await screen.findByRole("dialog", { name: "Project settings" })).toBeVisible();
  });

  it("shows a primary folder unavailable notice instead of an extra-folder notice", async () => {
    const project = {
      ...makeProject(1, "Demo", "/repo/main"),
      primaryFolderId: "f-main",
      folderRevision: 2,
      folders: [
        { id: "f-main", projectId: 1, path: "/repo/main" },
        { id: "f-extra", projectId: 1, path: "/repo/extra" },
      ],
    };
    const ipc = createMockIpc({
      projectsList: vi.fn(async () => [project]),
      sessionsList: vi.fn(async () => []),
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async (target) => target.kind === "newProject"
        ? {
            scope: { kind: "project", projectId: 1 },
            cwd: "/repo/main",
            roots: ["/repo/main", "/repo/extra"],
            availableRoots: ["/repo/extra"],
            unavailableRoots: ["/repo/main"],
            folderRevision: 2,
            directory: null,
          }
        : null),
    });
    act(() => useAppStore.getState().selectProject(1));
    renderWithProviders(<Workspace />, { ipc });
    expect(
      await screen.findByText(
        "Primary folder is unavailable: /repo/main. In project settings, locate it or choose another primary and remove the old folder from the project. Available folders: /repo/extra.",
      ),
    ).toBeVisible();
    expect(screen.queryByText(/Some project folders are unavailable/)).toBeNull();
  });
});
