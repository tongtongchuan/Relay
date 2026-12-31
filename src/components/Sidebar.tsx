import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertTriangle,
  Archive,
  ArrowDown,
  ArrowUp,
  ListChecks,
  Pin,
  PinOff,
  ChevronRight,
  Clock3,
  Folder,
  ListFilter,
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

import { useAppStore } from "../stores/appStore";
import { isUnread } from "../stores/reading";
import { primaryPath, independentTarget, projectTarget, sessionTarget, targetKey } from "../lib/conversations";
import { cn } from "../lib/cn";
import { formatRelativeTime, isMacPlatform } from "../lib/format";
import type { Project, SessionSummary, SidebarChange, SidebarLayout } from "../lib/ipc";
import { matchesSidebarFilter, sidebarLists, sentAt } from "../lib/sidebar";
import { ArchiveModal, BatchToolbar } from "./ConversationBatch";
import { useBatch, type BatchAction } from "../hooks/useBatch";
import { OrderHandle, SidebarResize } from "./SidebarControls";
import { useI18n } from "../i18n";
import { useThreadExport } from "../hooks/useThreadExport";
import type { ThreadReplica } from "../stores/threadStore";
import { idleBlocker, isActiveTurnStatus, isWaiting, isWaitingStatus, projectBusy } from "../stores/threadStore";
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
  layout: SidebarLayout;
  onLayout: (patch: Partial<SidebarLayout>) => void;
  onChangeOrder: (change: SidebarChange) => Promise<boolean>;
  onBatch: BatchAction;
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
  onDeleteThread: ThreadAction;
  onInterruptThread: ThreadAction;
  onCleanupThread: ThreadAction;
  onOpenSettings: () => void;
  onHideSidebar: () => void;
  dark: boolean;
  onToggleTheme: () => void;
}

interface ContextMenuState {
  x: number;
  y: number;
  rowKey: string;
}

function openKeyboardMenu(event: React.KeyboardEvent<HTMLButtonElement>) {
  if (event.nativeEvent.isComposing) return;
  if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
    event.preventDefault();
    event.currentTarget.parentElement?.querySelector<HTMLButtonElement>('[aria-haspopup="menu"]')?.click();
  }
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
  layout,
  onLayout,
  onChangeOrder,
  onBatch,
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
  onDeleteThread,
  onInterruptThread,
  onCleanupThread,
  onOpenSettings,
  onHideSidebar,
  dark,
  onToggleTheme,
}: SidebarProps) {
  const { t, locale } = useI18n();
  const submitting = useAppStore((state) => state.submittingTargets);
  const draftBadge = <span className="shrink-0 text-[11px] font-medium text-accent-ink">{t("sidebar.draft")}</span>;
  const exportAction = useThreadExport();
  const modifier = isMacPlatform() ? "⌘" : "Ctrl";
  const selectedRow = useRef<HTMLButtonElement>(null);
  const [clickedRow, setClickedRow] = useState<{ id: string; pinned: boolean } | null>(null);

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
  const focusContextMenu = useCallback((node: HTMLDivElement | null) => {
    node?.querySelector<HTMLButtonElement>("button:enabled")?.focus();
  }, []);

  useEffect(() => {
    if (!contextMenu) return;
    const close = () => setContextMenu(null);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" || event.key === "Tab") close();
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

  // Keep only the target in state. Availability, labels and callbacks come
  // from the same render as the row's keyboard and dropdown actions.
  const contextMenuFor = (rowKey: string, items: MenuAction[]) => contextMenu?.rowKey === rowKey && createPortal(
    <div
      className="fixed z-50"
      style={{
        left: Math.min(contextMenu.x, window.innerWidth - 220),
        top: Math.max(8, Math.min(contextMenu.y, window.innerHeight - 410)),
      }}
      onPointerDown={(event) => event.stopPropagation()}
      ref={focusContextMenu}
    >
      <MenuItems items={items} onSelect={() => setContextMenu(null)} />
    </div>,
    document.body,
  );

  const [archiveOpen, setArchiveOpen] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [announcement, setAnnouncement] = useState("");
  const normalizedFilter = filterText.trim().toLowerCase();
  const { groups, pinned, independent, archived, unique } = useMemo(
    () => sidebarLists(projects, sessionsByProject, independentSessions),
    [projects, sessionsByProject, independentSessions],
  );
  const owners = new Map(projects.map((p) => [p.id, p]));
  const matches = ({ title, session }: SessionSummary) =>
    matchesSidebarFilter(title, session.projectId === null ? undefined : owners.get(session.projectId)?.displayName, normalizedFilter);
  const ownerName = (id: number | null) => id == null ? t("sidebar.independent") : owners.get(id)?.displayName ?? `#${id}`;
  const batch = useBatch(unique.filter(matches), onBatch, ownerName, threadStates);
  const pins = pinned.filter(matches);
  const solo = independent.filter(matches);
  const projectViews = groups.map(({ project, active }) => ({ project, active: active.filter(matches) }))
    .filter(({ project, active }) => active.length || project.displayName.toLowerCase().includes(normalizedFilter));
  // A keyed button can move without remounting. Follow the selected entry
  // when its position changes, without scrolling on streaming updates.
  const isSelected = ({ session }: SessionSummary) => session.threadId === activeThreadId;
  const selectedPinIndex = pins.findIndex(isSelected);
  const ownerRows = activeProjectId == null ? solo : projectViews.find(({ project }) => project.id === activeProjectId)?.active;
  const projectVisible = activeProjectId != null && (!!normalizedFilter ||
    (!layout.projectsCollapsed && !layout.collapsedProjects.includes(activeProjectId)));
  const preferPin = selectedPinIndex >= 0 && (!!normalizedFilter || !layout.pinnedCollapsed) &&
    (!projectVisible || clickedRow?.id !== activeThreadId || clickedRow.pinned);
  const ownerVisible = activeProjectId == null ? !!normalizedFilter || !layout.independentCollapsed : projectVisible;
  const selectedIndex = preferPin ? selectedPinIndex : ownerVisible ? ownerRows?.findIndex(isSelected) : undefined;
  useLayoutEffect(() => {
    selectedRow.current?.scrollIntoView?.({ block: "nearest" });
  }, [activeThreadId, preferPin, selectedIndex]);

  const pendingThreads = unique.filter(({ session }) => isWaiting(threadStates[session.threadId]));
  const nextWaiting = () => {
    const current = pendingThreads.findIndex(({ session }) => session.threadId === activeThreadId);
    const { projectId, threadId } = pendingThreads[(current + 1) % pendingThreads.length].session;
    onFilterTextChange("");
    (onJumpToPending ?? onSelectThread)(projectId, threadId);
    requestAnimationFrame(() => selectedRow.current?.scrollIntoView?.({ block: "nearest" }));
  };

  const move = async (change: SidebarChange, name: string, index: number) => {
    const trigger = document.activeElement;
    if (!await onChangeOrder(change)) return;
    setAnnouncement(t("sidebar.moved", { name, position: index + 1 }));
    if (trigger instanceof HTMLElement && trigger.isConnected &&
        (document.activeElement === document.body || document.activeElement === trigger)) {
      trigger.focus({ preventScroll: true });
      trigger.scrollIntoView?.({ block: "nearest" });
    }
  };
  const canMove = !normalizedFilter && !selecting;
  const movementActions = (index: number, count: number, reorder: (target: number) => void): MenuAction[] =>
    canMove && count > 1 ? [
      { id: "up", label: t("sidebar.moveUp"), icon: ArrowUp, disabled: index === 0, onSelect: () => reorder(index - 1) },
      { id: "down", label: t("sidebar.moveDown"), icon: ArrowDown, disabled: index === count - 1, onSelect: () => reorder(index + 1) },
    ] : [];

  const totals = (rows: SessionSummary[]) => {
    let unread = 0, running = 0, waiting = 0;
    for (const { session } of rows) {
      const replica = threadStates[session.threadId];
      if (unreadThreads[session.threadId] ?? isUnread(session.readingState)) unread++;
      if (isWaiting(replica)) waiting++;
      else if (replica && isActiveTurnStatus(replica.snapshot.status)) running++;
    }
    const label = [
      unread && t("sidebar.unreadCount", { count: unread }),
      running && t("sidebar.runningCount", { count: running }),
      waiting && t("thread.pendingCount", { count: waiting }),
    ].filter(Boolean).join(" · ");
    return label ? <span className="block text-[11px] font-normal text-muted" title={label}>{label}</span> : null;
  };
  const heading = (key: "pinnedCollapsed" | "projectsCollapsed" | "independentCollapsed", label: string, rows: SessionSummary[]) => {
    const open = !layout[key] || !!normalizedFilter;
    return (
      <button type="button" aria-expanded={open} disabled={!!normalizedFilter}
        className="flex min-h-8 min-w-0 flex-1 items-center gap-1 pl-1 text-left text-xs font-medium text-muted hover:text-ink"
        onClick={() => onLayout({ [key]: open })}>
        <ChevronRight aria-hidden="true" className={cn("size-3.5 shrink-0", open && "rotate-90")} />
        <span>{label} {!open && totals(rows)}</span>
      </button>
    );
  };
  const toggleId = (ids: number[], id: number) => ids.includes(id) ? ids.filter((v) => v !== id) : [...ids, id];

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
    const blocker = submitting.has(targetKey(sessionTarget(session.threadId))) ? "sidebar.archiveStarting" : idleBlocker(replica);
    const blocked = blocker && t(blocker);
    const unread = unreadThreads[session.threadId] ?? isUnread(session.readingState);
    return [
      {
        id: "pin",
        label: t(session.pinOrder == null ? "sidebar.pin" : "sidebar.unpin"),
        icon: session.pinOrder == null ? Pin : PinOff,
        onSelect: () => void onChangeOrder({ kind: "pin", threadId: session.threadId, pinned: session.pinOrder == null }),
      },
      {
        id: "rename",
        label: t("sidebar.menu.rename"),
        icon: Pencil,
        onSelect: () => onRenameThread(projectId, summary),
      },
      {
        id: "fork",
        label: blocked ? t("fork.busy") : t("sidebar.menu.fork"),
        disabled: !!blocked,
        icon: GitFork,
        onSelect: () => onForkThread(projectId, summary),
      },
      ...(onMarkRead ? [{
        id: "mark-read",
        label: unread ? t("sidebar.markRead") : t("sidebar.markUnread"),
        icon: unread ? MailOpen : Mail,
        onSelect: () => onMarkRead(summary, unread),
      }] : []),
      {
        id: "folder",
        label: t("sidebar.menu.openFolder"),
        icon: FolderOpen,
        onSelect: () => onOpenThreadFolder(session.threadId),
      },
      exportAction(session.threadId, summary.title),
      {
        id: "archive",
        label: blocked ? t("sidebar.archiveBlocked", { reason: blocked }) : t("sidebar.menu.archive"),
        title: blocked ?? undefined,
        disabled: !!blocked,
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
        disabled: !!blocked,
        title: blocked ?? undefined,
        icon: Trash2,
        danger: true,
        separatorBefore: true,
        onSelect: () => onDeleteThread(projectId, summary),
      },
    ];
  };

  const renderThreadRow = (project: Project | null, summary: SessionSummary, pinIndex?: number) => {
    const projectId = project?.id ?? null;
    const owner = project?.displayName ?? t("sidebar.independent");
    const { session } = summary;
    const rowKey = (pinIndex == null ? "thread:" : "pin:") + session.threadId;
    const selected = activeThreadId === session.threadId;
    const replica = threadStates[session.threadId];
    const status = replica?.snapshot.status ?? "idle";
    const unread = unreadThreads[session.threadId] ?? isUnread(session.readingState);
    const waiting = replica?.snapshot.pendingRequests.length ?? 0;
    const time = formatRelativeTime(sentAt(summary), locale);
    const title = summary.title || t("sidebar.untitled");
    const reorder = (target: number) => {
      if (pins[target]) void move({ kind: "movePin", threadId: session.threadId, targetId: pins[target].session.threadId }, title, target);
    };
    const actions = buildThreadActions(projectId, summary);
    if (pinIndex != null) actions.splice(1, 0, ...movementActions(pinIndex, pins.length, reorder));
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
          data-order={pinIndex}
          className={cn(
            "reveal-row flex items-center gap-2 rounded-lg px-2 py-1.5 text-xs text-muted",
            selected && "font-semibold text-ink",
          )}
          title={t("sidebar.missing")}
        >
          <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-warning" aria-hidden="true" />
          <span className="min-w-0 flex-1 truncate">
            {summary.title || t("sidebar.missing")}
            {pinIndex != null && <span className="block truncate text-[11px]">{owner}</span>}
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
        data-order={pinIndex}
        className={cn(
          "reveal-row relative flex items-center rounded-lg transition-colors hover:bg-panel-2",
          selected ? "bg-panel-3/70 font-semibold text-ink" : "text-ink-soft hover:text-ink",
        )}
        onContextMenu={(event) => {
          if (selecting) return;
          event.preventDefault();
          event.stopPropagation();
          setContextMenu({ x: event.clientX, y: event.clientY, rowKey });
        }}
      >
        {contextMenuFor(rowKey, actions)}
        {selecting && batch.checkbox(summary)}
        {pinIndex != null && canMove && pins.length > 1 && <OrderHandle name={title} move={reorder} />}
        <button
          type="button"
          ref={selected && preferPin === (pinIndex != null) ? selectedRow : null}
          aria-current={selected ? "page" : undefined}
          onKeyDown={openKeyboardMenu}
          onClick={() => {
            setClickedRow({ id: session.threadId, pinned: pinIndex != null });
            onSelectThread(projectId, session.threadId);
          }}
          className={cn(
            "flex min-w-0 flex-1 items-center gap-2.5 pr-3 pl-2.5 text-left max-lg:gap-2 max-lg:pr-2 max-lg:pl-1.5",
            pinIndex != null && project ? "py-1.5" : "h-9",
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
            {pinIndex != null && project && (
              <span className="block truncate text-[11.5px] font-normal text-muted" title={primaryPath(project)}>
                {owner}
              </span>
            )}
          </span>
          {pinIndex == null && session.pinOrder != null && <Pin role="img" aria-label={t("sidebar.pinned")} className="size-3 shrink-0 text-muted" />}
          {drafts[targetKey(sessionTarget(session.threadId))] && draftBadge}
          <span className="row-time min-w-6 shrink-0 text-right text-[11.5px] font-normal tabular-nums text-muted">
            {time}
          </span>
        </button>
        {!selecting && <div className="row-tools thread-menu right-1 flex">
          <DropdownMenu
            label={t("sidebar.menu.threadActions")}
            items={actions}
            trigger={
              <Button variant="ghost" size="icon-sm">
                <MoreHorizontal className="size-3.5" aria-hidden="true" />
              </Button>
            }
          />
        </div>}
      </div>
    );
  };

  return (
    <aside className="relative flex h-full shrink-0 flex-col bg-rail" style={{ width: layout.width }}>
      <SidebarResize width={layout.width} commit={(width) => onLayout({ width })} />
      <span aria-live="polite" className="sr-only">{announcement}</span>
      <header className="px-4">
        <div className="reveal-row flex h-16 items-center gap-1.5 pl-1">
          <RelayMark className="size-6" />
          <span className="text-lg font-semibold tracking-[-0.04em]">{t("app.name")}</span>
          {pendingThreads.length > 0 ? (
            <button
              type="button"
              className="flex shrink-0 items-center gap-1 py-1 text-xs text-muted hover:text-ink hover:underline"
              title={t("thread.pendingCount", { count: pendingThreads.length })}
              aria-label={t("thread.pendingCount", { count: pendingThreads.length })}
              onClick={nextWaiting}
            >
              <Clock3 className="size-3.5" aria-hidden="true" />{pendingThreads.length}
            </button>
          ) : null}
          <div className="flex-1" />
          {unique.length > 0 && !selecting && (
            <Button variant="ghost" size="icon-sm" className="shrink-0" aria-label={t("sidebar.select")} title={t("sidebar.select")}
              onClick={() => setSelecting(true)}><ListChecks className="size-4" /></Button>
          )}
          <Button
            variant="ghost"
            size="icon"
            className="shrink-0 text-muted"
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

        <Button variant="ghost" className="reveal-row mt-0.5 w-full justify-start gap-3 px-1.5 text-[13.5px] text-ink"
          aria-keyshortcuts="Control+K Meta+K" onClick={() => useAppStore.getState().setSearchOpen(true)}>
          <Search className="size-4 text-muted" aria-hidden="true" />
          {t("search.title")}
          <kbd aria-hidden="true" className="row-tools ml-auto font-sans text-[11px] font-normal text-muted">{modifier} K</kbd>
        </Button>
        <div className="reveal-row relative mt-0.5">
          <ListFilter
            className="pointer-events-none absolute left-[7px] top-1/2 size-4 -translate-y-1/2 text-muted"
            aria-hidden="true"
          />
          <input
            ref={search}
            value={filterText}
            disabled={batch.busy || !!batch.confirmation}
            onChange={(event) => onFilterTextChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape" && !event.nativeEvent.isComposing) {
                onFilterTextChange("");
                event.currentTarget.blur();
              }
            }}
            placeholder={t("search.sidebarFilter")}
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
        {selecting && <div className="my-2 max-h-[40vh] overflow-auto rounded-lg bg-panel-2 p-2">
          <BatchToolbar batch={batch} onCancel={() => { setSelecting(false); batch.reset(); }} />
        </div>}
      </header>
      <div data-sidebar-scroll className="mt-3 min-h-0 flex-1 space-y-3 scroll-py-2 overflow-y-auto px-3 pb-3">
        {pins.length > 0 && (
          <section aria-label={t("sidebar.pinned")}>
            {heading("pinnedCollapsed", t("sidebar.pinned"), pins)}
            {(!layout.pinnedCollapsed || normalizedFilter) && <div>
              {pins.map((row, i) => renderThreadRow(row.session.projectId == null ? null : owners.get(row.session.projectId)!, row, i))}
            </div>}
          </section>
        )}
        <section aria-label={t("sidebar.title")}>
          <div className="reveal-row flex items-center justify-between pr-1">
            {heading("projectsCollapsed", t("sidebar.title"), projectViews.flatMap(({ active }) => active))}
            <Button variant="ghost" size="icon-sm" aria-label={t("sidebar.addProject")} title={t("sidebar.addProject")}
              onClick={onAddProject} disabled={addingProject}>
              <FolderPlus className="size-4" aria-hidden="true" />
            </Button>
          </div>
          {(!layout.projectsCollapsed || normalizedFilter) && <>
        {projectsLoading ? (
          <div className="space-y-2 px-2 py-3">
            {[0, 1, 2].map((item) => (
              <div key={item} className="h-8 animate-pulse rounded-lg bg-panel-2" />
            ))}
          </div>
        ) : projects.length === 0 && !normalizedFilter ? (
          <div className="mx-2 mt-6 px-4 py-6 text-center">
            <Folder className="mx-auto h-5 w-5 text-muted-2" aria-hidden="true" />
            <div className="mt-2 text-xs font-medium text-ink-soft">
              {t("sidebar.noProjectsTitle")}
            </div>
            <p className="mt-1 text-[11px] leading-relaxed text-muted">
              {t("sidebar.noProjectsDescription")}
            </p>
          </div>
        ) : (
          <div className="space-y-1">
            {projectViews.map(({ project, active }, index) => {
              const collapsed = !normalizedFilter && layout.collapsedProjects.includes(project.id);
              const expanded = layout.expandedProjects.includes(project.id);
              const visible = normalizedFilter || expanded ? active :
                active.filter(({ session }, i) => i < 5 || session.threadId === activeThreadId);
              const reorder = (target: number) => {
                if (projects[target]) void move({ kind: "moveProject", projectId: project.id, targetId: projects[target].id }, project.displayName, target);
              };
              const rowKey = "project:" + project.id;
              const selectedProject = activeProjectId === project.id;
              const locked = projectBusy(project.id, threadStates, submitting);
              const projectActions: MenuAction[] = [
                {
                  id: "new-thread",
                  label: t("sidebar.menu.newThread"),
                  icon: Plus,
                  onSelect: () => onNewThread(project.id),
                },
                ...movementActions(index, projects.length, reorder),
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
                  disabled: locked,
                  title: locked ? t("sidebar.projectBusy") : undefined,
                  icon: Trash2,
                  danger: true,
                  separatorBefore: true,
                  onSelect: () => onRemoveProject(project),
                },
              ];

              return (
                <section key={project.id} data-order={index} className="rounded-xl">
                  <div
                    className={cn(
                      "reveal-row relative flex min-h-9 items-center gap-1 rounded-lg pr-1 pl-1 transition-colors hover:bg-panel-2",
                      selectedProject && !activeThreadId ? "text-ink" : "text-ink-soft",
                    )}
                    onContextMenu={(event) => {
                      event.preventDefault();
                      setContextMenu({ x: event.clientX, y: event.clientY, rowKey });
                    }}
                  >
                    {contextMenuFor(rowKey, projectActions)}
                    {canMove && projects.length > 1 && <OrderHandle name={project.displayName} move={reorder} />}
                    <button
                      type="button"
                      className="relative flex size-6 shrink-0 items-center justify-center rounded-md text-muted hover:text-ink"
                      aria-expanded={!collapsed}
                      disabled={Boolean(normalizedFilter)}
                      aria-label={collapsed ? t("sidebar.expandProject") : t("sidebar.collapseProject")}
                      onClick={() => onLayout({ collapsedProjects: toggleId(layout.collapsedProjects, project.id) })}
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
                      onKeyDown={openKeyboardMenu}
                      className="project-content min-h-9 min-w-0 flex-1 py-1 text-left"
                      title={primaryPath(project)}
                    >
                      <span className="flex items-center gap-2">
                        <span className="truncate text-sm font-semibold">{project.displayName}</span>
                        {drafts[targetKey(projectTarget(project.id))] && draftBadge}
                      </span>
                      {collapsed && totals(active)}
                    </button>
                    <div className="row-tools project-menu right-1 flex shrink-0">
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
                        visible.map((summary) => renderThreadRow(project, summary))
                      ) : (
                        <div className="px-2.5 py-1.5 text-[11px] text-muted-2">
                          {t("sidebar.noThreads")}
                        </div>
                      )}
                      {!normalizedFilter && active.length > 5 && (expanded || visible.length < active.length) &&
                        <Button variant="ghost" size="xs" className="ml-4 text-muted" aria-expanded={expanded}
                          onClick={() => onLayout({ expandedProjects: toggleId(layout.expandedProjects, project.id) })}>
                          {t(expanded ? "sidebar.showLess" : "sidebar.showMore")}
                        </Button>}
                    </div>
                  ) : null}
                </section>
              );
            })}
          </div>
        )}
          </>}
        </section>
        {solo.length > 0 && (
          <section aria-label={t("sidebar.independent")}>
            {heading("independentCollapsed", t("sidebar.independent"), solo)}
            {(!layout.independentCollapsed || normalizedFilter) && solo.map((summary) => renderThreadRow(null, summary))}
          </section>
        )}
        {normalizedFilter && !projectViews.length && !solo.length && !pins.length &&
          <p className="mx-2 text-center text-xs text-muted">{t("sidebar.noMatches")}</p>}
      </div>

      <Button variant="ghost" className="mx-4 shrink-0 justify-start gap-3 px-1.5 text-[13.5px]"
        aria-label={`${t("sidebar.archived")} ${archived.length}`} aria-haspopup="dialog" disabled={batch.busy}
        onClick={() => setArchiveOpen(true)}>
        <Archive className="size-4" aria-hidden="true" />
        {t("sidebar.archived")}
        {archived.some(({ session }) => session.codexArchivePending) &&
          <AlertTriangle className="size-3.5 text-warning" aria-label={t("sidebar.pendingSync")} />}
        <span className="ml-auto text-xs tabular-nums text-muted">{archived.length}</span>
      </Button>
      {archiveOpen && <ArchiveModal rows={archived} projects={projects} onClose={() => setArchiveOpen(false)}
        onBatch={onBatch} onPreview={onSelectThread} onCleanup={onCleanupThread} />}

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
    </aside>
  );
}
