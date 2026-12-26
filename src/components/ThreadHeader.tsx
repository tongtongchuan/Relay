import { Search, ArchiveRestore, ArrowLeft, Copy, FolderOpen, MoreHorizontal, PanelLeftOpen, Trash2 } from "lucide-react";

import { primaryPath } from "../lib/conversations";
import { useI18n } from "../i18n";
import { useThreadExport } from "../hooks/useThreadExport";
import type { Project, SessionSummary, ThreadSnapshot } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { NavigationButtons } from "./NavigationButtons";
import { Button } from "./ui/Button";
import { DropdownMenu } from "./ui/Menu";
import { Badge, StatusDot } from "./ui/Status";

export interface ThreadHeaderProps {
  snapshot?: ThreadSnapshot;
  session?: SessionSummary | null;
  forkSource?: SessionSummary;
  onOpenSource?: () => void;
  project?: Project | null;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
  onBackToParent?: () => void;
  directoryPath?: string;
  onRelocate?: () => void;
  onOpenFolder?: () => void;
  onUnarchive?: () => void;
  onDelete?: () => void;
}

export function ThreadHeader({
  snapshot,
  session,
  forkSource,
  onOpenSource,
  project,
  sidebarVisible,
  onShowSidebar,
  onBackToParent,
  directoryPath,
  onRelocate,
  onOpenFolder,
  onUnarchive,
  onDelete,
}: ThreadHeaderProps) {
  const { t } = useI18n();
  const path = project ? primaryPath(project) : directoryPath;
  const exportAction = useThreadExport();
  const archived = session?.session.archivedAt != null;
  const sharedFolder = directoryPath && session?.session.forkedFrom && session.session.directoryId != null;
  const threadId = snapshot?.threadId ?? session?.session.threadId;
  const title = snapshot || session
    ? snapshot?.title || session?.title || t(snapshot?.readOnly ? "thread.subagent" : "thread.untitled")
    : t("thread.untitledDraft");

  const copy = async (value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      useAppStore.getState().showToast(t("onboarding.copied"), "success");
    } catch {
      useAppStore.getState().showToast(t("common.copyFailed"), "error");
    }
  };

  return (
    <header
      className="flex h-16 shrink-0 items-center gap-3 px-7"
      data-testid="thread-header"
    >
      <NavigationButtons />
      {!sidebarVisible ? (
        <Button
          variant="ghost"
          size="icon"
          aria-label={t("thread.sidebarHidden")}
          title={t("thread.sidebarHidden")}
          onClick={onShowSidebar}
        >
          <PanelLeftOpen className="size-[17px]" aria-hidden="true" />
        </Button>
      ) : null}
      {snapshot?.readOnly && onBackToParent ? (
        <Button variant="ghost" size="sm" icon={ArrowLeft} onClick={onBackToParent}>
          {t("thread.backToParent")}
        </Button>
      ) : null}
      {project ? (
        <>
          <span className="max-w-[30%] truncate text-sm text-muted" title={primaryPath(project)}>
            {project.displayName}
          </span>
          <span className="text-muted-2" aria-hidden="true">/</span>
        </>
      ) : null}
      <div className="min-w-0 flex-1">
        <h1 className="truncate text-sm font-semibold" title={title}>{title}</h1>
        {session?.session.forkedFrom && (
          forkSource && onOpenSource ? (
            <button
              type="button"
              className="block max-w-full truncate text-xs text-accent-ink hover:underline"
              title={forkSource.title}
              onClick={onOpenSource}
            >
              {t("fork.source", { title: forkSource.title || t("thread.untitled") })}
            </button>
          ) : (
            <div className="truncate text-xs text-muted">{t("fork.sourceUnavailable")}</div>
          )
        )}
        {snapshot?.parentThreadId && snapshot.readOnly ? (
          <div className="truncate text-xs text-muted">
            {t("thread.parentThread")}: {snapshot.parentThreadId.slice(0, 8)}
          </div>
        ) : null}
      </div>
      {snapshot?.readOnly ? <Badge tone="accent">{t("thread.readOnly")}</Badge> : null}
      {archived ? <span className="shrink-0 text-xs text-muted">{t("thread.archivedReadOnly")}</span> : null}
      {archived && onUnarchive ? (
        <Button variant="ghost" size="sm" icon={ArchiveRestore} onClick={onUnarchive}>
          {t("thread.unarchiveAction")}
        </Button>
      ) : null}
      {snapshot && !snapshot.readOnly && !archived ? (
        <span role="status" className="inline-flex shrink-0 items-center gap-2 text-xs text-muted">
          {snapshot.status !== "idle" ? <StatusDot status={snapshot.status} /> : null}
          {snapshot.status === "idle" ? t("app.ready") : t(`sidebar.status.${snapshot.status}`)}
        </span>
      ) : null}
      {threadId && !snapshot?.readOnly && (
        <Button variant="ghost" size="icon" title={t("search.find")} aria-label={t("search.find")}
          aria-keyshortcuts="Control+F Meta+F" onClick={() => useAppStore.getState().setFindOpen(true)}>
          <Search className="size-4" aria-hidden="true" />
        </Button>
      )}
      {directoryPath && onOpenFolder && (
        <Button
          variant="ghost"
          size={sharedFolder ? "sm" : "icon"}
          title={sharedFolder ? `${directoryPath}\n${t("directory.forkShared")}` : directoryPath}
          aria-label={t("sidebar.menu.openFolder")}
          aria-description={sharedFolder ? t("directory.forkShared") : undefined}
          onClick={onOpenFolder}
        >
          <FolderOpen className="size-4" aria-hidden="true" />
          {sharedFolder ? <span className="max-lg:hidden">{t("directory.shared")}</span> : null}
        </Button>
      )}
      {(path && onOpenFolder) || threadId ? (
        <DropdownMenu
          label={t("thread.more")}
          trigger={
            <Button variant="ghost" size="icon" aria-label={t("thread.more")}>
              <MoreHorizontal className="size-[18px]" aria-hidden="true" />
            </Button>
          }
          items={[
            ...(path && onOpenFolder ? [
              { id: "open", label: t("sidebar.menu.openFolder"), icon: FolderOpen, onSelect: onOpenFolder },
              { id: "path", label: t("thread.copyPath"), icon: Copy, onSelect: () => void copy(path) },
            ] : []),
            ...(onRelocate ? [{
              id: "locate", label: t("directory.locate"), icon: FolderOpen, onSelect: onRelocate,
            }] : []),
            ...(threadId ? [{
              id: "id", label: t("thread.copyId"), icon: Copy, onSelect: () => void copy(threadId),
            }] : []),
            ...(threadId && !snapshot?.readOnly ? [exportAction(threadId, title)] : []),
            ...(archived && onDelete ? [{
              id: "delete", label: t("sidebar.menu.delete"), icon: Trash2,
              onSelect: onDelete, danger: true, separatorBefore: true,
            }] : []),
          ]}
        />
      ) : null}
    </header>
  );
}
