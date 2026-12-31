import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "../stores/appStore";
import { createThreadReplica } from "../stores/threadStore";
import { makeProject, makeSession, makeSessionSummary, makeSnapshot, sampleProject, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Sidebar, type SidebarProps } from "./Sidebar";

function makeProps(overrides: Partial<SidebarProps> = {}): SidebarProps {
  return {
    projects: [sampleProject],
    sessionsByProject: { 1: [makeSessionSummary()] },
    activeProjectId: 1,
    activeThreadId: null,
    threadStates: {},
    unreadThreads: {},
    filterText: "",
    layout: sampleSettings.sidebarLayout,
    onLayout: vi.fn(),
    onChangeOrder: vi.fn(async () => true),
    onBatch: vi.fn(async () => false),
    onFilterTextChange: vi.fn(),
    onAddProject: vi.fn(),
    onSelectProject: vi.fn(),
    onSelectThread: vi.fn(),
    independentSessions: [],
    onOpenThreadFolder: vi.fn(),
    onNewThread: vi.fn(),
    onRenameProject: vi.fn(),
    onOpenProjectSettings: vi.fn(),
    onRemoveProject: vi.fn(),
    onOpenProjectFolder: vi.fn(),
    onRenameThread: vi.fn(),
    onForkThread: vi.fn(),
    onArchiveThread: vi.fn(),
    onDeleteThread: vi.fn(),
    onInterruptThread: vi.fn(),
    onCleanupThread: vi.fn(),
    onOpenSettings: vi.fn(),
    onHideSidebar: vi.fn(),
    onToggleTheme: vi.fn(),
    dark: false,
    ...overrides,
  };
}

describe("Sidebar", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  });

  it("filters only by project name and thread title, never by preview content", () => {
    const alpha = makeProject(1, "Alpha repo");
    const beta = makeProject(2, "Beta repo", "/tmp/beta");
    const alphaSession = makeSessionSummary({
      session: { ...makeSessionSummary().session, projectId: 1, threadId: "a-1" },
      title: "Build pipeline",
      preview: "mentions Zephyr",
    });
    const betaSession = makeSessionSummary({
      session: { ...makeSessionSummary().session, projectId: 2, threadId: "b-1" },
      title: "Write docs",
      preview: "Alpha details live here",
    });
    const props = makeProps({
      projects: [alpha, beta],
      sessionsByProject: { 1: [alphaSession], 2: [betaSession] },
    });
    const { rerender } = renderWithProviders(<Sidebar {...props} filterText="Alpha" />);

    expect(screen.getByText("Alpha repo")).toBeInTheDocument();
    expect(screen.getByText("Build pipeline")).toBeInTheDocument();
    expect(screen.queryByText("Beta repo")).not.toBeInTheDocument();
    expect(screen.queryByText("Write docs")).not.toBeInTheDocument();

    rerender(<Sidebar {...props} filterText="Zephyr" />);
    expect(screen.getByText("No projects or threads match your filter")).toBeInTheDocument();
    expect(screen.queryByText("Build pipeline")).not.toBeInTheDocument();
  });

  it("keeps archives out of the active filter and uses an independent archive search", () => {
    const props = makeProps({
      sessionsByProject: {
        1: [makeSessionSummary({
          title: "Old notes",
          session: { ...makeSessionSummary().session, archivedAt: 123 },
        })],
      },
      layout: { ...sampleSettings.sidebarLayout, collapsedProjects: [1] },
      filterText: "notes",
    });
    renderWithProviders(<Sidebar {...props} />);
    expect(screen.queryByText("Old notes")).not.toBeInTheDocument();
    expect(screen.getByText("No projects or threads match your filter")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /Archived/ }));
    expect(screen.getByText("Old notes")).toBeVisible();
    const search = screen.getByRole("searchbox");
    fireEvent.change(search, { target: { value: "abc" } });
    expect(screen.queryByText("Old notes")).not.toBeInTheDocument();
    expect(props.onLayout).not.toHaveBeenCalled();
  });

  it("focuses search with / and clears it on Escape", () => {
    const props = makeProps({ filterText: "Fix" });
    renderWithProviders(<Sidebar {...props} />);
    const input = screen.getByRole("textbox", { name: "Search" });
    fireEvent.keyDown(document, { key: "/" });
    expect(input).toHaveFocus();
    fireEvent.keyDown(input, { key: "Escape" });
    expect(props.onFilterTextChange).toHaveBeenCalledWith("");
    expect(input).not.toHaveFocus();
  });

  it("combines archives across projects, newest first, and keeps the correct owner for each action", async () => {
    const active = makeSessionSummary({
      session: { ...makeSessionSummary().session, threadId: "active-1" },
      title: "Active work",
    });
    const archived = makeSessionSummary({
      session: {
        ...makeSessionSummary().session,
        threadId: "archived-1",
        archivedAt: 1_700_000_000_000,
      },
      title: "Old work",
    });
    const recent = makeSessionSummary({
      session: { ...archived.session, projectId: 2, threadId: "archived-2", archivedAt: 1_700_000_002_000 },
      title: "Recent notes",
    });
    const props = makeProps({
      projects: [sampleProject, makeProject(2, "Project B")],
      sessionsByProject: { 1: [active, archived], 2: [recent] },
      layout: { ...sampleSettings.sidebarLayout, collapsedProjects: [2] },
    });
    renderWithProviders(<Sidebar {...props} />);
    const toggle = screen.getByRole("button", { name: /Archived 2/ });
    expect(toggle).toHaveAttribute("aria-haspopup", "dialog");
    expect(screen.queryByText("Old work")).not.toBeInTheDocument();
    expect(screen.queryByText("Recent notes")).not.toBeInTheDocument();
    fireEvent.click(toggle);
    const section = within(screen.getByRole("dialog", { name: "Archived" }));
    const rows = section.getAllByRole("button", { name: /Old work|Recent notes/ });
    expect(rows[0]).toHaveTextContent("Recent notes");
    expect(rows[0]).toHaveTextContent("Project B");
    expect(rows[1]).toHaveTextContent("Demo Project");
    expect(section.queryByText("Active work")).toBeNull();
    fireEvent.click(rows[0]);
    expect(props.onSelectThread).toHaveBeenCalledWith(2, "archived-2");
    expect(screen.queryByRole("dialog")).toBeNull();
    fireEvent.click(toggle);
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Recent notes" }));
    fireEvent.click(screen.getByRole("button", { name: "Unarchive" }));
    expect(props.onBatch).toHaveBeenCalledWith("restore", "archived-2");
    expect(await screen.findByText("1 of 1 updated")).toBeVisible();
  });

  it("shares project state at both entries, keeps a pinned independent thread unique and orders by submission", () => {
    const projectRows = Array.from({ length: 8 }, (_, index) => makeSessionSummary({
      title: "Work " + index, updatedAt: 100 - index,
      session: makeSession({ threadId: "p" + index, lastSentAt: index, pinOrder: index === 0 ? 1 : null }),
    }));
    const solo = makeSessionSummary({ title: "Solo", session: makeSession({ threadId: "solo", projectId: null, pinOrder: 2 }) });
    const props = makeProps({
      activeThreadId: "p0", sessionsByProject: { 1: projectRows }, independentSessions: [solo],
      drafts: { "session:p0": true }, unreadThreads: { p0: true },
    });
    renderWithProviders(<Sidebar {...props} />);
    const pins = within(screen.getByRole("region", { name: "Pinned" }));
    const project = within(screen.getByRole("region", { name: "Projects" }));
    expect(screen.getAllByText("Solo")).toHaveLength(1);
    expect(screen.queryByRole("region", { name: "Independent conversations" })).toBeNull();
    expect(pins.getAllByText(/Solo|Work 0/).map((node) => node.textContent)).toEqual(["Solo", "Work 0"]);
    expect(pins.getByRole("button", { current: "page" })).toHaveTextContent("Demo Project");
    expect(project.getAllByText(/Work /).map((node) => node.textContent)).toEqual(
      ["Work 7", "Work 6", "Work 5", "Work 4", "Work 3", "Work 0"],
    );
    expect(screen.getAllByRole("button", { current: "page" })).toHaveLength(2);
    expect(screen.getAllByText("Draft")).toHaveLength(2);
    expect(screen.getAllByRole("img", { name: "Unread activity" })).toHaveLength(2);
    fireEvent.click(project.getByText("Show more"));
    expect(props.onLayout).toHaveBeenCalledWith({ expandedProjects: [1] });
    fireEvent.keyDown(project.getByRole("button", { current: "page" }), { key: "F10", shiftKey: true });
    fireEvent.click(screen.getByRole("menuitem", { name: "Unpin" }));
    expect(props.onChangeOrder).toHaveBeenCalledWith({ kind: "pin", threadId: "p0", pinned: false });
  });

  it("reorders from the keyboard and by pointer, with resize limits", async () => {
    const props = makeProps({
      projects: [sampleProject, makeProject(2, "Other")],
      sessionsByProject: { 1: ["a", "b"].map((id, i) =>
        makeSessionSummary({ title: id, session: makeSession({ threadId: id, pinOrder: i }) })) },
    });
    renderWithProviders(<Sidebar {...props} />);
    const separator = screen.getByRole("separator", { name: "Resize sidebar" });
    fireEvent.keyDown(separator, { key: "End" });
    expect(props.onLayout).toHaveBeenCalledWith({ width: 440 });
    fireEvent.click(screen.getAllByRole("button", { name: "Project actions" })[1]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Move up" }));
    expect(props.onChangeOrder).toHaveBeenCalledWith({ kind: "moveProject", projectId: 2, targetId: 1 });
    expect(await screen.findByText("Other moved to position 1")).toBeInTheDocument();
    const a = screen.getByRole("button", { name: "Reorder a" });
    fireEvent.keyDown(a, { key: "ArrowUp" });
    expect(props.onChangeOrder).toHaveBeenCalledWith({ kind: "movePin", threadId: "a", targetId: "b" });
    expect(await screen.findByText("a moved to position 1")).toBeInTheDocument();
    const b = screen.getByRole("button", { name: "Reorder b" });
    b.setPointerCapture = vi.fn();
    fireEvent.pointerDown(b, { pointerId: 4, button: 0, clientY: 0 });
    fireEvent.pointerMove(b, { pointerId: 4, clientY: 80 });
    await waitFor(() => expect(a.parentElement).toHaveAttribute("data-drop", "after"));
    fireEvent.pointerUp(b, { pointerId: 4, clientY: 80 });
    expect(props.onChangeOrder).toHaveBeenCalledWith({ kind: "movePin", threadId: "b", targetId: "a" });
    expect(await screen.findByText("b moved to position 2")).toBeInTheDocument();
  });

  it("archives a multi-selection once per ID and reports pending sync separately from a busy failure", async () => {
    const props = makeProps({
      sessionsByProject: { 1: [
        makeSessionSummary({ title: "Report", session: makeSession({ threadId: "a", pinOrder: 1 }) }),
        makeSessionSummary({ title: "Build", session: makeSession({ threadId: "b" }) }),
      ] },
      onBatch: vi.fn(async (_, id) => {
        if (id === "b") throw { code: "archive.running", message: "busy" };
        return true;
      }),
    });
    renderWithProviders(<Sidebar {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Select conversations" }));
    const both = screen.getAllByRole("checkbox", { name: "Select Report" });
    fireEvent.click(both[0]);
    expect(both[1]).toBeChecked();
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Build" }));
    fireEvent.click(screen.getByRole("button", { name: "Archive" }));
    expect(await screen.findByText("1 of 2 updated")).toBeVisible();
    expect(screen.getByText("Report · Demo Project · Archive sync pending")).toBeVisible();
    expect(screen.getByText("Build · Demo Project · Wait for the turn to finish")).toBeVisible();
    expect(props.onBatch).toHaveBeenCalledTimes(2);
    expect(both[0]).not.toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Select Build" })).toBeChecked();
  });

  it("filters archives by owner and permanently deletes only explicitly confirmed IDs", async () => {
    const props = makeProps({
      sessionsByProject: { 1: [makeSessionSummary({ title: "Notes", session: makeSession({ archivedAt: 3 }) })] },
      independentSessions: ["Trip", "Later"].map((title) => makeSessionSummary({
        title, session: makeSession({ threadId: title, projectId: null, archivedAt: 4 }),
      })),
    });
    renderWithProviders(<Sidebar {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Archived 3" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Notes" }));
    fireEvent.change(screen.getByRole("combobox"), { target: { value: "null" } });
    expect(screen.queryByText("Notes")).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Trip" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(screen.getByText(/Permanently delete the selected/)).toHaveTextContent(/Working files will be kept/);
    expect(props.onBatch).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "Select Later" }));
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Delete permanently" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
    expect(await screen.findByText("2 of 2 updated")).toBeVisible();
    expect(props.onBatch).toHaveBeenCalledTimes(2);
    expect(props.onBatch).toHaveBeenCalledWith("delete", "Trip");
    expect(props.onBatch).toHaveBeenCalledWith("delete", "Later");
  });

  it("uses one named indicator even when a running thread is unread and selected", () => {
    const props = makeProps({
      unreadThreads: { "thread-1": true },
      activeThreadId: "thread-1",
      threadStates: {
        "thread-1": createThreadReplica(makeSnapshot({ status: "running" })),
      },
    });
    const { rerender } = renderWithProviders(<Sidebar {...props} />);
    expect(screen.getAllByRole("img")).toHaveLength(1);
    expect(screen.getByRole("img", { name: /Running.*Unread activity/ })).toBeVisible();
    expect(screen.getByRole("button", { current: "page" })).toHaveAttribute("title", expect.stringContaining("Running"));
    rerender(<Sidebar {...props} threadStates={{}} />);
    expect(screen.getByRole("img", { name: "Unread activity" })).toBeVisible();
    rerender(<Sidebar {...props} threadStates={{}} unreadThreads={{}} />);
    expect(screen.queryByRole("img")).toBeNull();
  });

  it("shows missing threads with cleanup as their only action", () => {
    const missing = makeSessionSummary({
      session: {
        ...makeSessionSummary().session,
        threadId: "missing-1",
        missing: true,
      },
      title: "Gone thread",
    });
    const props = makeProps({ sessionsByProject: { 1: [missing] } });
    renderWithProviders(<Sidebar {...props} />);

    expect(screen.getByText("Missing in Codex")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Thread actions" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Clean up record" }));
    expect(props.onCleanupThread).toHaveBeenCalledWith(1, missing);
    expect(props.onSelectThread).not.toHaveBeenCalled();
  });

  it("keeps optional questions running without a waiting shortcut", () => {
    const props = makeProps({
      threadStates: {
        "thread-1": createThreadReplica(makeSnapshot({
          status: "running",
          activeTurnId: "turn-1",
          pendingRequests: [{
            requestId: "optional",
            createdAt: 1,
            kind: { type: "userInput", itemId: "q", turnId: "turn-1", isBlocking: false, questions: [] },
          }],
        })),
      },
    });
    renderWithProviders(<Sidebar {...props} />);
    expect(screen.getByRole("img", { name: "Running" })).toBeVisible();
    expect(screen.queryByRole("button", { name: "1 waiting" })).toBeNull();
  });

  it("includes a status-only wait in the collapsed count and the header shortcut", () => {
    const props = makeProps({
      layout: { ...sampleSettings.sidebarLayout, projectsCollapsed: true },
      threadStates: { "thread-1": createThreadReplica(makeSnapshot({ status: "waitingInput", pendingRequests: [] })) },
    });
    renderWithProviders(<Sidebar {...props} />);
    expect(screen.getByRole("button", { name: "Projects 1 waiting" })).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(screen.getByRole("button", { name: "1 waiting" }));
    expect(props.onSelectThread).toHaveBeenCalledWith(1, "thread-1");
  });

  it("counts a pinned pending thread once and navigates to the waiting thread", () => {
    const summary = makeSessionSummary({ session: makeSession({ pinOrder: 42 }) });
    const props = makeProps({
      sessionsByProject: { 1: [summary] },
      threadStates: {
        "thread-1": createThreadReplica(makeSnapshot({
          status: "waitingApproval",
          activeTurnId: "turn-1",
          pendingRequests: [
            {
              requestId: "req-1",
              createdAt: 1,
              kind: {
                type: "commandApproval",
                itemId: "item-1",
                turnId: "turn-1",
                command: "ls",
                cwd: null,
                reason: null,
                decisions: ["accept", "decline"].map((kind) => ({ id: kind, kind, description: null })),
              },
            },
          ],
        })),
      },
    });
    renderWithProviders(<Sidebar {...props} />);
    expect(screen.getAllByRole("img", { name: /Waiting for approval.*1 waiting/ })).toHaveLength(2);
    fireEvent.click(screen.getByRole("button", { name: "1 waiting" }));
    expect(props.onSelectThread).toHaveBeenCalledWith(1, summary.session.threadId);
  });

  it("opens project settings from the project actions menu", () => {
    const props = makeProps();
    renderWithProviders(<Sidebar {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Project actions" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Project settings" }));
    expect(props.onOpenProjectSettings).toHaveBeenCalledWith(sampleProject);
  });
});
