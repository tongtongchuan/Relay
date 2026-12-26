import { fireEvent, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "../stores/appStore";
import { createThreadReplica } from "../stores/threadStore";
import { makeProject, makeSessionSummary, makeSnapshot, sampleProject, sampleSettings } from "../test/mockIpc";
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
    collapsedProjects: {},
    archivedExpanded: false,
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
    onUnarchiveThread: vi.fn(),
    onDeleteThread: vi.fn(),
    onInterruptThread: vi.fn(),
    onCleanupThread: vi.fn(),
    onToggleProjectCollapsed: vi.fn(),
    onToggleArchived: vi.fn(),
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

  it("reveals matching archives independently of collapsed projects and restores the previous state", () => {
    const props = makeProps({
      sessionsByProject: {
        1: [makeSessionSummary({
          title: "Old notes",
          session: { ...makeSessionSummary().session, archivedAt: 123 },
        })],
      },
      collapsedProjects: { 1: true },
      filterText: "notes",
    });
    const { rerender } = renderWithProviders(<Sidebar {...props} />);
    expect(screen.getByText("Old notes")).toBeVisible();
    expect(screen.queryByText("No projects or threads match your filter")).toBeNull();
    expect(screen.getByRole("button", { name: /Archived/ })).toHaveAttribute("aria-expanded", "true");
    rerender(<Sidebar {...props} filterText="" />);
    expect(screen.queryByText("Old notes")).not.toBeInTheDocument();
    expect(props.onToggleProjectCollapsed).not.toHaveBeenCalled();
    expect(props.onToggleArchived).not.toHaveBeenCalled();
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

  it("combines archives across projects, newest first, and keeps the correct owner for each action", () => {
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
      collapsedProjects: { 2: true },
    });
    const { rerender } = renderWithProviders(<Sidebar {...props} />);
    const toggle = screen.getByRole("button", { name: /Archived 2/ });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("Old work")).not.toBeInTheDocument();
    expect(screen.queryByText("Recent notes")).not.toBeInTheDocument();
    fireEvent.click(toggle);
    expect(props.onToggleArchived).toHaveBeenCalledWith();

    rerender(<Sidebar {...props} archivedExpanded />);
    const section = within(screen.getByRole("region", { name: "Archived" }));
    const rows = section.getAllByRole("button", { name: /Old work|Recent notes/ });
    expect(rows[0]).toHaveTextContent("Recent notes");
    expect(rows[0]).toHaveTextContent("Project B");
    expect(rows[1]).toHaveTextContent("Demo Project");
    expect(section.queryByText("Active work")).toBeNull();
    fireEvent.click(rows[0]);
    expect(props.onSelectThread).toHaveBeenCalledWith(2, "archived-2");
    fireEvent.click(section.getAllByRole("button", { name: "Thread actions" })[0]);
    fireEvent.click(screen.getByRole("menuitem", { name: "Unarchive" }));
    expect(props.onUnarchiveThread).toHaveBeenCalledWith(2, recent);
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

  it("labels pending requests and navigates to the waiting thread", () => {
    const summary = makeSessionSummary();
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
    expect(screen.getByRole("img", { name: /Waiting for approval.*1 waiting/ })).toBeVisible();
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
