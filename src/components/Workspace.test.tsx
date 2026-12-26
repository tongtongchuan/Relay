import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { projectTarget, sessionScope } from "../lib/conversations";
import type { CodexDefaults, ConversationTarget, RelayIpc, SessionSummary, TimelineItem } from "../lib/ipc";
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
      threadReadArchived: vi.fn(async () => history),
      threadUnarchive: vi.fn(async () => { current = summary; }),
    });
    useAppStore.setState({ activeProjectId: 1, collapsedProjects: { 1: true } });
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
      threadReadArchived: vi.fn<() => Promise<TimelineItem[]>>()
        .mockRejectedValueOnce(new Error("Read failed"))
        .mockResolvedValueOnce([]),
    });
    useThreadStore.getState().upsertSnapshot(makeSnapshot());
    useAppStore.setState({ activeProjectId: 1, archivedExpanded: true });
    renderWithProviders(<Workspace />, { ipc });

    fireEvent.click(await screen.findByRole("button", { name: /Read later/ }));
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
    useThreadStore.getState().upsertSnapshot(makeSnapshot({ threadId: "thread-1" }));
    useAppStore.setState({
      activeProjectId: 1,
      activeThreadId: "thread-1",
      activeSubagent: { parentThreadId: "thread-1", childThreadId: "child-1" },
    });
    renderWithProviders(<Workspace />, { ipc });

    expect(await screen.findByText("Subagent result")).toBeInTheDocument();
    expect(screen.getByText("Read-only subagent")).toBeInTheDocument();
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
    fireEvent.click(within(dialog).getByRole("button", { name: "Clean up record" }));
    await waitFor(() => expect(ipc.threadCleanupMissing).toHaveBeenCalledWith("missing-1"));
    expect(ipc.threadDelete).not.toHaveBeenCalled();
  });
});
