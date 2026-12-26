import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Archive,
  ArchiveRestore,
  ChevronRight,
  Folder,
  FolderOpen,
  FolderPlus,
  GitFork,
  Mail,
  MailOpen,
  Moon,
  MoreHorizontal,
  PanelLeftClose,
  Pencil,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
  Square,
  SquarePen,
  Sun,
  Trash2,
  X,
} from "lucide-react";

import { isUnread } from "../stores/reading";
import { primaryPath, independentTarget, projectTarget, sessionTarget, targetKey } from "../lib/conversations";
import { cn } from "../lib/cn";
import { formatRelativeTime, isMacPlatform } from "../lib/format";
import type { Project, SessionSummary } from "../lib/ipc";
import { useI18n } from "../i18n";
import type { ThreadReplica } from "../stores/threadStore";
import { isActiveTurnStatus, isWaitingStatus } from "../stores/threadStore";
import { Button } from "./ui/Button";
import { DropdownMenu, MenuItems, type MenuAction } from "./ui/Menu";
import { RelayMark } from "./ui/Logo";
import { StatusDot } from "./ui/Status";

type ThreadAction = (projectId: number | null, session: SessionSummary) => void;

export interface SidebarProps {
  projects: Project[];
  sessionsByProject: Record<number, SessionSummary[]>;
  independentSessions: SessionSummary[];
  onOpenThreadFolder: (threadId: string) => void;
  activeProjectId: number | null;
  activeThreadId: string | null;
  threadStates: Record<string, ThreadReplica>;
  unreadThreads: Record<string, boolean>;
  drafts?: Record<string, boolean>;
  onMarkRead?: (session: SessionSummary, read: boolean) => void;
  onJumpToPending?: (projectId: number | null, threadId: string) => void;
  filterText: string;
  collapsedProjects: Record<number, boolean>;
  archivedExpanded: boolean;
  projectsLoading?: boolean;
  addingProject?: boolean;
  onFilterTextChange: (value: string) => void;
  onAddProject: () => void;
  onSelectProject: (projectId: number) => void;
  onSelectThread: (projectId: number | null, threadId: string) => void;
  onNewThread: (projectId: number | null) => void;
  onRenameProject: (project: Project) => void;
  onOpenProjectSettings: (project: Project) => void;
  onRemoveProject: (project: Project) => void;
  onOpenProjectFolder: (project: Project) => void;
  onRenameThread: ThreadAction;
  onForkThread: ThreadAction;
  onArchiveThread: ThreadAction;
  onUnarchiveThread: ThreadAction;
  onDeleteThread: ThreadAction;
  onInterruptThread: ThreadAction;
  onCleanupThread: ThreadAction;
  onToggleProjectCollapsed: (projectId: number) => void;
  onToggleArchived: () => void;
  onOpenSettings: () => void;
  onHideSidebar: () => void;
  dark: boolean;
  onToggleTheme: () => void;
}

interface ContextMenuState {
  x: number;
  y: number;
  items: MenuAction[];
}

export function Sidebar({
  projects,
  sessionsByProject,
  independentSessions,
  onOpenThreadFolder,
  activeProjectId,
  activeThreadId,
  threadStates,
  unreadThreads,
  drafts = {},
  onMarkRead,
  onJumpToPending,
  filterText,
  collapsedProjects,
  archivedExpanded,
  projectsLoading = false,
  addingProject = false,
  onFilterTextChange,
  onAddProject,
  onSelectProject,
  onSelectThread,
  onNewThread,
  onRenameProject,
  onOpenProjectSettings,
  onRemoveProject,
  onOpenProjectFolder,
  onRenameThread,
  onForkThread,
  onArchiveThread,
  onUnarchiveThread,
  onDeleteThread,
  onInterruptThread,
  onCleanupThread,
  onToggleProjectCollapsed,
  onToggleArchived,
  onOpenSettings,
  onHideSidebar,
  dark,
  onToggleTheme,
}: SidebarProps) {
  const { t, locale } = useI18n();
  const draftBadge = <span className="shrink-0 text-[11px] font-medium text-accent-ink">{t("sidebar.draft")}</span>;
  const modifier = isMacPlatform() ? "⌘" : "Ctrl";
  const selectedRow = useRef<HTMLButtonElement>(null);
  const revealSelected = useCallback((row: HTMLButtonElement | null) => {
    selectedRow.current = row;
    row?.scrollIntoView?.({ block: "nearest" });
  }, []);

  const search = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const focusSearch = (event: KeyboardEvent) => {
      if (event.key !== "/" || event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return;
      if (document.querySelector('[role="dialog"], [role="menu"]')) return;
      if ((event.target as HTMLElement)?.closest?.("input, textarea, select, [contenteditable]")) return;
      event.preventDefault();
      search.current?.focus();
      search.current?.select();
    };
    document.addEventListener("keydown", focusSearch);
    return () => document.removeEventListener("keydown", focusSearch);
  }, []);

  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);

  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    document.addEventListener("pointerdown", close);
    window.addEventListener("blur", close);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("pointerdown", close);
      window.removeEventListener("blur", close);
      document.removeEventListener("keydown", onKey);
    };
  }, [contextMenu]);

  const normalizedFilter = filterText.trim().toLowerCase();
  const pendingThreads = useMemo(
    () => projects.flatMap(({ id }) => sessionsByProject[id] ?? []).concat(independentSessions)
      .filter(({ session }) => threadStates[session.threadId]?.snapshot.pendingRequests.length > 0),
    [projects, sessionsByProject, independentSessions, threadStates],
  );

  const nextWaiting = () => {
    const current = pendingThreads.findIndex(({ session }) => session.threadId === activeThreadId);
    const { projectId, threadId, archivedAt } = pendingThreads[(current + 1) % pendingThreads.length].session;
    onFilterTextChange("");
    if (archivedAt != null) {
      if (!archivedExpanded) onToggleArchived();
    } else if (projectId !== null && collapsedProjects[projectId]) {
      onToggleProjectCollapsed(projectId);
    }
    (onJumpToPending ?? onSelectThread)(projectId, threadId);
    requestAnimationFrame(() => selectedRow.current?.scrollIntoView?.({ block: "nearest" }));
  };

  const { projectViews, independent, archived } = useMemo(() => {
    const projectViews: { project: Project; active: SessionSummary[] }[] = [];
    const archived: { project: Project | null; summary: SessionSummary }[] = [];
    for (const project of projects) {
      const projectMatches = !normalizedFilter || project.displayName.toLowerCase().includes(normalizedFilter);
      const active: SessionSummary[] = [];
      for (const summary of sessionsByProject[project.id] ?? []) {
        if (!projectMatches && !summary.title.toLowerCase().includes(normalizedFilter)) continue;
        if (summary.session.archivedAt != null) {
          archived.push({ project, summary });
        } else {
          active.push(summary);
        }
      }
      if (projectMatches || active.length) {
        active.sort((a, b) => (b.updatedAt ?? b.session.createdAt) - (a.updatedAt ?? a.session.createdAt));
        projectViews.push({ project, active });
      }
    }
    const independent = independentSessions.filter((summary) => {
      if (!summary.title.toLowerCase().includes(normalizedFilter)) return false;
      if (summary.session.archivedAt == null) return true;
      archived.push({ project: null, summary });
      return false;
    });
    archived.sort((a, b) => (b.summary.session.archivedAt ?? 0) - (a.summary.session.archivedAt ?? 0));
    return { projectViews, independent, archived };
  }, [projects, sessionsByProject, independentSessions, normalizedFilter]);

  // Matching archived threads are visible during search without changing the saved expansion.
  const archivedOpen = archivedExpanded || Boolean(normalizedFilter);

  const buildThreadActions = (
    projectId: number | null,
    summary: SessionSummary,
  ): MenuAction[] => {
    const { session } = summary;
    if (session.missing) {
      return [
        {
          id: "cleanup",
          label: t("sidebar.menu.cleanup"),
          icon: Trash2,
          danger: true,
          onSelect: () => onCleanupThread(projectId, summary),
        },
      ];
    }
    const replica = threadStates[session.threadId];
    const running = replica ? isActiveTurnStatus(replica.snapshot.status) : false;
    const archived = session.archivedAt != null;
    const unread = unreadThreads[session.threadId] ?? isUnread(session.readingState);
    return [
      {
        id: "rename",
        label: t("sidebar.menu.rename"),
        icon: Pencil,
        onSelect: () => onRenameThread(projectId, summary),
      },
      {
        id: "fork",
        label: t("sidebar.menu.fork"),
        icon: GitFork,
        onSelect: () => onForkThread(projectId, summary),
      },
      ...(onMarkRead && !archived ? [{
        id: "mark-read",
        label: unread ? t("sidebar.markRead") : t("sidebar.markUnread"),
        icon: unread ? MailOpen : Mail,
        onSelect: () => onMarkRead(summary, unread),
      }] : []),
      ...(projectId === null ? [{
        id: "folder",
        label: t("sidebar.menu.openFolder"),
        icon: FolderOpen,
        onSelect: () => onOpenThreadFolder(session.threadId),
      }] : []),
      archived
        ? {
            id: "unarchive",
            label: t("sidebar.menu.unarchive"),
            icon: ArchiveRestore,
            onSelect: () => onUnarchiveThread(projectId, summary),
          }
        : {
            id: "archive",
            label: t("sidebar.menu.archive"),
            icon: Archive,
            onSelect: () => onArchiveThread(projectId, summary),
          },
      ...(running
        ? [
            {
              id: "interrupt",
              label: t("sidebar.menu.interrupt"),
              icon: Square,
              onSelect: () => onInterruptThread(projectId, summary),
            } satisfies MenuAction,
          ]
        : []),
      {
        id: "delete",
        label: t("sidebar.menu.delete"),
        icon: Trash2,
        danger: true,
        separatorBefore: true,
        onSelect: () => onDeleteThread(projectId, summary),
      },
    ];
  };

  const renderThreadRow = (project: Project | null, summary: SessionSummary) => {
    const projectId = project?.id ?? null;
    const owner = project?.displayName ?? t("sidebar.independent");
    const { session } = summary;
    const selected = activeThreadId === session.threadId;
    const replica = threadStates[session.threadId];
    const status = replica?.snapshot.status ?? "idle";
    const unread = unreadThreads[session.threadId] ?? isUnread(session.readingState);
    const waiting = replica?.snapshot.pendingRequests.length ?? 0;
    const time = formatRelativeTime(session.archivedAt ?? summary.updatedAt ?? session.createdAt, locale);
    const title = summary.title || t("sidebar.untitled");
    const actions = buildThreadActions(projectId, summary);
    const indicator = waiting > 0 && !isWaitingStatus(status) ? "pending"
      : status !== "idle" ? status
      : session.codexArchivePending ? "pendingSync"
      : unread ? "unread"
      : null;
    const description = [
      status !== "idle" && t(`sidebar.status.${status}`),
      waiting > 0 && t("thread.pendingCount", { count: waiting }),
      session.codexArchivePending && t("sidebar.pendingSync"),
      unread && t("sidebar.unread"),
    ].filter(Boolean).join(" · ");

    if (session.missing) {
      return (
        <div
          key={session.threadId}
          className={cn(
            "reveal-row flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs text-muted",
            selected && "font-semibold text-ink",
          )}
          title={t("sidebar.missing")}
        >
          <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-warning" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate">
            {summary.title || t("sidebar.missing")}
            {session.archivedAt != null && <span className="block truncate text-[11px]">{owner}</span>}
          </span>
          <span className="shrink-0 text-[10px] text-muted-2">{t("sidebar.missing")}</span>
          <Button
            variant="ghost"
            size="icon-sm"
            className="row-tools"
            aria-label={t("sidebar.menu.cleanup")}
            title={t("sidebar.menu.cleanup")}
            onClick={() => onCleanupThread(projectId, summary)}
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      );
    }

    return (
      <div
        key={session.threadId}
        className={cn(
          "reveal-row relative flex items-center rounded-lg transition-colors hover:bg-panel-2",
          selected ? "bg-panel-3/70 font-semibold text-ink" : "text-ink-soft hover:text-ink",
        )}
        onContextMenu={(event) => {
          event.preventDefault();
          event.stopPropagation();
          setContextMenu({ x: event.clientX, y: event.clientY, items: actions });
        }}
      >
        <button
          type="button"
          ref={selected ? revealSelected : null}
          aria-current={selected ? "page" : undefined}
          onClick={() => onSelectThread(projectId, session.threadId)}
          className={cn(
            "flex min-w-0 flex-1 items-center gap-2.5 pr-3 pl-2.5 text-left max-lg:gap-2 max-lg:pr-2 max-lg:pl-1.5",
            session.archivedAt != null ? "py-1.5" : "h-9",
          )}
          title={description ? `${title} · ${description}` : title}
        >
          {indicator ? (
            <StatusDot status={indicator} label={description} className="size-[7px]" />
          ) : (
            <span className="w-[7px] shrink-0" aria-hidden="true" />
          )}
          <span className="min-w-0 flex-1">
            <span className="block truncate text-[13.5px]">{title}</span>
            {session.archivedAt != null && (
              <span className="block truncate text-[11.5px] font-normal text-muted" title={project ? primaryPath(project) : owner}>
                {owner}
              </span>
            )}
          </span>
          {drafts[targetKey(sessionTarget(session.threadId))] && draftBadge}
          <span className="row-time min-w-6 shrink-0 text-right text-[11.5px] font-normal tabular-nums text-muted">
            {time}
          </span>
        </button>
        <div className="row-tools thread-menu right-1 flex">
          <DropdownMenu
            label={t("sidebar.menu.threadActions")}
            items={actions}
            trigger={
              <Button variant="ghost" size="icon-sm">
                <MoreHorizontal className="size-3.5" aria-hidden="true" />
              </Button>
            }
          />
        </div>
      </div>
    );
  };

  return (
    <aside className="flex h-full w-[clamp(15rem,22vw,18rem)] shrink-0 flex-col bg-rail">
      <header className="px-4">
        <div className="reveal-row flex h-16 items-center gap-2.5 pl-1">
          <RelayMark className="size-6" />
          <span className="text-lg font-semibold tracking-[-0.04em]">{t("app.name")}</span>
          {pendingThreads.length > 0 ? (
            <button
              type="button"
              className="py-1 text-xs text-muted hover:text-ink hover:underline"
              onClick={nextWaiting}
            >
              {t("thread.pendingCount", { count: pendingThreads.length })}
            </button>
          ) : null}
          <Button
            variant="ghost"
            size="icon"
            className="row-tools ml-auto text-muted"
            aria-label={t("sidebar.hide")}
            title={`${t("sidebar.hide")} (${modifier} B)`}
            onClick={onHideSidebar}
          >
            <PanelLeftClose className="size-[17px]" aria-hidden="true" />
          </Button>
        </div>
        <Button
          variant="ghost"
          className="reveal-row mt-1 w-full justify-start gap-3 px-1.5 text-[13.5px] text-ink"
          onClick={() => onNewThread(null)}
        >
          <SquarePen className="size-4 text-accent" aria-hidden="true" />
          {t("sidebar.newThread")}
          {drafts[targetKey(independentTarget)] && draftBadge}
          <kbd aria-hidden="true" className="row-tools ml-auto font-sans text-[11px] font-normal text-muted">{modifier} N</kbd>
        </Button>

        <div className="reveal-row relative mt-0.5">
          <Search
            className="pointer-events-none absolute left-[7px] top-1/2 size-4 -translate-y-1/2 text-muted"
            aria-hidden="true"
          />
          <input
            ref={search}
            value={filterText}
            onChange={(event) => onFilterTextChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && !event.nativeEvent.isComposing) {
                onFilterTextChange("");
                event.currentTarget.blur();
              }
            }}
            placeholder={t("sidebar.searchPlaceholder")}
            aria-label={t("sidebar.searchPlaceholder")}
            aria-keyshortcuts="/"
            className="h-9 w-full rounded-lg bg-transparent pr-8 pl-[35px] text-[13.5px] text-ink outline-none transition-colors placeholder:text-ink-soft hover:bg-panel-2 focus:bg-panel-2"
          />
          {filterText ? (
            <button
              type="button"
              aria-label={t("sidebar.clearFilter")}
              onClick={() => {
                onFilterTextChange("");
                search.current?.focus();
              }}
              className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-1 text-muted hover:text-ink"
            >
              <X className="size-3.5" aria-hidden="true" />
            </button>
          ) : (
            <kbd aria-hidden="true" className="row-tools absolute top-1/2 right-3 -translate-y-1/2 font-sans text-xs text-muted">/</kbd>
          )}
        </div>
        <div className="reveal-row mt-5 mb-1 flex items-center justify-between pl-1.5 text-xs font-medium text-muted">
          {t("sidebar.title")}
          <Button
            variant="ghost"
            size="icon"
            className={projects.length ? "row-tools" : undefined}
            aria-label={t("sidebar.addProject")}
            title={t("sidebar.addProject")}
            onClick={onAddProject}
            disabled={addingProject}
          >
            <FolderPlus className="size-4" aria-hidden="true" />
          </Button>
        </div>
      </header>

      <div className={cn("min-h-0 scroll-py-2 overflow-y-auto px-3 pb-3", !normalizedFilter && "flex-1")}>
        {projectsLoading ? (
          <div className="space-y-2 px-2 py-3">
            {[0, 1, 2].map((item) => (
              <div key={item} className="h-8 animate-pulse rounded-lg bg-panel-2" />
            ))}
          </div>
        ) : projects.length === 0 ? (
          <div className="mx-2 mt-6 px-4 py-6 text-center">
            <Folder className="mx-auto h-5 w-5 text-muted-2" aria-hidden="true" />
            <div className="mt-2 text-xs font-medium text-ink-soft">
              {t("sidebar.noProjectsTitle")}
            </div>
            <p className="mt-1 text-[11px] leading-relaxed text-muted">
              {t("sidebar.noProjectsDescription")}
            </p>
          </div>
        ) : !projectViews.length && !independent.length && !archived.length ? (
          <div className="mx-2 mt-6 text-center text-xs text-muted">
            {t("sidebar.noMatches")}
          </div>
        ) : (
          <div className="space-y-4">
            {projectViews.map(({ project, active }) => {
              const collapsed = !normalizedFilter && Boolean(collapsedProjects[project.id]);
              const selectedProject = activeProjectId === project.id;
              const projectActions: MenuAction[] = [
                {
                  id: "new-thread",
                  label: t("sidebar.menu.newThread"),
                  icon: Plus,
                  onSelect: () => onNewThread(project.id),
                },
                {
                  id: "rename",
                  label: t("sidebar.menu.rename"),
                  icon: Pencil,
                  onSelect: () => onRenameProject(project),
                },
                {
                  id: "settings",
                  label: t("sidebar.menu.projectSettings"),
                  icon: SlidersHorizontal,
                  onSelect: () => onOpenProjectSettings(project),
                },
                {
                  id: "open-folder",
                  label: t("sidebar.menu.openFolder"),
                  icon: FolderOpen,
                  onSelect: () => onOpenProjectFolder(project),
                },
                {
                  id: "remove",
                  label: t("sidebar.menu.remove"),
                  icon: Trash2,
                  danger: true,
                  separatorBefore: true,
                  onSelect: () => onRemoveProject(project),
                },
              ];

              return (
                <section key={project.id} className="rounded-xl">
                  <div
                    className={cn(
                      "reveal-row flex h-9 items-center gap-2 rounded-lg pr-1 pl-1.5 transition-colors hover:bg-panel-2",
                      selectedProject && !activeThreadId ? "text-ink" : "text-ink-soft",
                    )}
                  >
                    <button
                      type="button"
                      className="relative flex size-6 shrink-0 items-center justify-center rounded-md text-muted hover:text-ink"
                      aria-expanded={!collapsed}
                      disabled={Boolean(normalizedFilter)}
                      aria-label={collapsed ? t("sidebar.expandProject") : t("sidebar.collapseProject")}
                      onClick={() => onToggleProjectCollapsed(project.id)}
                    >
                      <Folder className="folder-icon size-4" aria-hidden="true" />
                      <ChevronRight
                        className={cn("row-tools absolute size-4", !collapsed && "rotate-90")}
                        aria-hidden="true"
                      />
                    </button>
                    <button
                      type="button"
                      onClick={() => onSelectProject(project.id)}
                      className="flex h-full min-w-0 flex-1 items-center gap-2.5 text-left"
                      title={primaryPath(project)}
                    >
                      <span className="truncate text-sm font-semibold">
                        {project.displayName}
                      </span>
                      {drafts[targetKey(projectTarget(project.id))] && draftBadge}
                    </button>
                    <div className="row-tools flex shrink-0">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={t("sidebar.newThread")}
                        title={t("sidebar.newThread")}
                        onClick={() => onNewThread(project.id)}
                      >
                        <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                      <DropdownMenu
                        label={t("sidebar.menu.projectActions")}
                        items={projectActions}
                        trigger={
                          <Button variant="ghost" size="icon-sm">
                            <MoreHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
                          </Button>
                        }
                      />
                    </div>
                  </div>

                  {!collapsed ? (
                    <div className="mt-0.5 pl-3 max-lg:pl-2">
                      {active.length > 0 ? (
                        active.map((summary) => renderThreadRow(project, summary))
                      ) : (
                        <div className="px-2.5 py-1.5 text-[11px] text-muted-2">
                          {t("sidebar.noThreads")}
                        </div>
                      )}
                    </div>
                  ) : null}
                </section>
              );
            })}
          </div>
        )}
        {independent.length > 0 && (
          <section className="mt-5" aria-label={t("sidebar.independent")}>
            <h2 className="mb-1 pl-1.5 text-xs font-medium text-muted">{t("sidebar.independent")}</h2>
            {independent.map((summary) => renderThreadRow(null, summary))}
          </section>
        )}
      </div>

      {archived.length > 0 && (
        <section
          className={cn(
            "mx-3 flex max-h-[38vh] shrink-0 flex-col",
            archivedOpen && projectViews.length > 0 && "border-t border-line pt-2.5",
          )}
          aria-label={t("sidebar.archived")}
        >
          <button
            type="button"
            aria-label={`${t("sidebar.archived")} ${archived.length}`}
            aria-expanded={archivedOpen}
            aria-controls={archivedOpen ? "archived-threads" : undefined}
            disabled={Boolean(normalizedFilter)}
            onClick={() => onToggleArchived()}
            className="flex h-9 w-full shrink-0 items-center gap-3 rounded-lg px-3 text-[13.5px] font-medium text-ink-soft transition-colors enabled:hover:bg-panel-2 enabled:hover:text-ink disabled:cursor-default"
          >
            <Archive className="size-4" aria-hidden="true" />
            <span className="flex-1 text-left">{t("sidebar.archived")}</span>
            <span className="text-xs font-normal tabular-nums text-muted">{archived.length}</span>
            <ChevronRight
              className={cn("size-3.5 text-muted transition-transform", archivedOpen && "rotate-90")}
              aria-hidden="true"
            />
          </button>
          {archivedOpen && (
            <div id="archived-threads" className="min-h-0 overflow-y-auto overscroll-contain pl-3 max-lg:pl-2">
              {archived.map(({ project, summary }) => renderThreadRow(project, summary))}
            </div>
          )}
        </section>
      )}

      <footer className="reveal-row mx-4 mt-auto flex shrink-0 items-center gap-2 pt-1 pb-4">
        <Button variant="ghost" className="flex-1 justify-start gap-3 px-1.5 text-[13.5px]" onClick={onOpenSettings}>
          <Settings className="size-[17px]" aria-hidden="true" />
          {t("settings.title")}
          <kbd aria-hidden="true" className="row-tools ml-auto font-sans text-[11px] font-normal text-muted">{modifier} ,</kbd>
        </Button>
        <Button
          variant="ghost"
          size="icon"
          className="row-tools"
          aria-label={t(dark ? "settings.theme.light" : "settings.theme.dark")}
          title={t(dark ? "settings.theme.light" : "settings.theme.dark")}
          onClick={onToggleTheme}
        >
          {dark ? <Sun className="size-4" /> : <Moon className="size-4" />}
        </Button>
      </footer>

      {contextMenu ? (
        <div
          className="fixed z-50"
          style={{
            left: Math.min(contextMenu.x, window.innerWidth - 220),
            top: Math.min(contextMenu.y, window.innerHeight - 260),
          }}
          onPointerDown={(event) => event.stopPropagation()}
        >
          <MenuItems items={contextMenu.items} onSelect={() => setContextMenu(null)} />
        </div>
      ) : null}
    </aside>
  );
}
