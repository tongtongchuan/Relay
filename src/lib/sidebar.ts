import type { Project, SessionSummary, SidebarLayout } from "./ipc";

// A pinned project conversation can already be visible in its project.
// Expand only the group needed to show at least one entry for the selection.
export function revealThread(layout: SidebarLayout, projectId: number | null, pinned: boolean): SidebarLayout | undefined {
  const projectVisible = projectId !== null && !layout.projectsCollapsed && !layout.collapsedProjects.includes(projectId);
  if (projectVisible) return;
  if (pinned) return layout.pinnedCollapsed ? { ...layout, pinnedCollapsed: false } : undefined;
  if (projectId === null) return layout.independentCollapsed ? { ...layout, independentCollapsed: false } : undefined;
  return { ...layout, projectsCollapsed: false, collapsedProjects: layout.collapsedProjects.filter((id) => id !== projectId) };
}

export function matchesSidebarFilter(title: string, owner: string | undefined, filter: string) {
  return !filter || title.toLowerCase().includes(filter) || !!owner?.toLowerCase().includes(filter);
}

export const sentAt = ({ session }: SessionSummary) => session.lastSentAt ?? session.createdAt;
const byId = (a: SessionSummary, b: SessionSummary) =>
  a.session.threadId < b.session.threadId ? -1 : a.session.threadId === b.session.threadId ? 0 : 1;

// Each thread has one canonical owner. Pins are references into that same
// collection, including when a notification and a list refresh overlap.
export function sidebarLists(
  projects: Project[],
  sessionsByProject: Record<number, SessionSummary[]>,
  independentSessions: SessionSummary[],
) {
  const seen = new Set<string>();
  const pinned: SessionSummary[] = [];
  const archived: SessionSummary[] = [];
  function collect(projectId: number | null, rows: SessionSummary[]) {
    const active: SessionSummary[] = [];
    for (const row of rows) {
      const { session } = row;
      if (session.projectId !== projectId || seen.has(session.threadId)) continue;
      seen.add(session.threadId);
      if (session.archivedAt != null) {
        archived.push(row);
        continue;
      }
      if (session.pinOrder != null) {
        pinned.push(row);
        if (projectId === null) continue;
      }
      active.push(row);
    }
    return active.sort((a, b) => sentAt(b) - sentAt(a) || byId(a, b));
  }
  const groups = projects.map((project) => ({
    project, active: collect(project.id, sessionsByProject[project.id] ?? []),
  }));
  const independent = collect(null, independentSessions);
  pinned.sort((a, b) => b.session.pinOrder! - a.session.pinOrder! || byId(a, b));
  archived.sort((a, b) => b.session.archivedAt! - a.session.archivedAt! || byId(a, b));
  const unique = [
    ...pinned,
    ...groups.flatMap(({ active }) => active.filter(({ session }) => session.pinOrder == null)),
    ...independent,
  ].filter(({ session }) => !session.missing);
  return { groups, independent, pinned, archived, unique };
}
