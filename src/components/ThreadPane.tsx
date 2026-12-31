import { useRef, lazy, Suspense, useCallback, useEffect, useState } from "react";
import {
  ChevronRight,
  FileWarning,
  Folder,
  MessageSquare,
  RefreshCw,
} from "lucide-react";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { independentTarget, primaryPath, projectTarget, sessionTarget } from "../lib/conversations";
import type { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { agentDetails } from "../lib/subagents";
import { codexNotice } from "../lib/codexNotice";
import { errorMessage } from "../lib/errors";
import type {
  ApprovalPreset,
  CodexDefaults,
  CollaborationModeInfo,
  Draft,
  ModelInfo,
  Project,
  SessionLocation,
  SessionSummary,
} from "../lib/ipc";
import { invalidateLocations, queryKeys, useArchivedHistoryQuery, useCodexDefaultsQuery, useProjectLocationQuery } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus, useThreadStore, type ThreadReplica } from "../stores/threadStore";
import { Composer, type ComposerHandle } from "./Composer";
import { ThreadHeader } from "./ThreadHeader";
import type { TimelineProps } from "./Timeline";
import { Banner } from "./ui/Banner";
import { NavigationButtons } from "./NavigationButtons";
import { Button } from "./ui/Button";
import { RelayMark } from "./ui/Logo";
import { Spinner } from "./ui/Status";

const LazyTimeline = lazy(() => import("./Timeline").then(({ Timeline }) => ({ default: Timeline })));

function TimelineLoading() {
  const { t } = useI18n();
  return (
    <div role="status" className="m-auto flex items-center gap-2 text-sm text-muted">
      <Spinner /> {t("thread.loading")}
    </div>
  );
}

function Timeline(props: TimelineProps) {
  return (
    <Suspense fallback={<TimelineLoading />}>
      <LazyTimeline {...props} />
    </Suspense>
  );
}

export interface ThreadPaneProps {
  project: Project | null;
  sessions: SessionSummary[];
  models?: ModelInfo[];
  collaborationModes: CollaborationModeInfo[] | undefined;
  draft: Draft | null | undefined;
  defaults?: CodexDefaults;
  defaultsPending?: boolean;
  defaultApprovalPreset: ApprovalPreset;
  actions: ReturnType<typeof useThreadActions>;
  onRequestDeleteThread: (threadId: string, currentTitle: string) => void;
  onRequestCleanupThread: (threadId: string, currentTitle: string) => void;
  onOpenProjectSettings?: () => void;
}

function ProjectFolderNotice({
  location,
  onOpenProjectSettings,
}: {
  location?: SessionLocation | null;
  onOpenProjectSettings?: () => void;
}) {
  const { t } = useI18n();
  if (!location || location.unavailableRoots.length === 0) return null;
  const primaryUnavailable = location.unavailableRoots.includes(location.cwd);
  const available = location.availableRoots.join(", ") || "—";
  const message = primaryUnavailable
    ? t("projectSettings.projectFolderNoticePrimary", { path: location.cwd, available })
    : t("projectSettings.projectFolderNoticeExtra", {
        paths: location.unavailableRoots.join(", "),
        available,
      });
  return (
    <Banner
      tone="warning"
      action={
        onOpenProjectSettings ? (
          <Button size="sm" variant="ghost" onClick={onOpenProjectSettings}>
            {t("projectSettings.open")}
          </Button>
        ) : undefined
      }
    >
      {message}
    </Banner>
  );
}

export function ThreadPane({
  project,
  sessions,
  models,
  collaborationModes,
  draft,
  defaults,
  defaultsPending,
  defaultApprovalPreset,
  actions,
  onRequestDeleteThread,
  onRequestCleanupThread,
  onOpenProjectSettings,
}: ThreadPaneProps) {
  const { t } = useI18n();
  const composer = useRef<ComposerHandle>(null);
  const activeThreadId = useAppStore((state) => state.activeThreadId);
  const destination = useAppStore((state) => state.destination);
  const activeSubagent = useAppStore((state) => state.activeSubagent);
  const sidebarVisible = useAppStore((state) => state.sidebarVisible);
  const setSidebarVisible = useAppStore((state) => state.setSidebarVisible);
  const threads = useThreadStore((state) => state.threads);

  const showSidebar = () => {
    setSidebarVisible(true);
    actions.persistSettings({ sidebarVisible: true });
  };

  const targetThreadId = activeSubagent?.childThreadId ?? activeThreadId;
  const targetReplica = targetThreadId ? threads[targetThreadId] : undefined;

  const currentSession = activeThreadId
    ? sessions.find((summary) => summary.session.threadId === activeThreadId) ?? null
    : null;

  const toastError = useCallback((error: unknown) => {
    useAppStore.getState().showToast(errorMessage(error, t), "error");
  }, [t]);
  const { ipc } = actions;
  const openUrl = useCallback((url: string) => {
    void ipc.shellOpenUrl(url).catch(toastError);
  }, [ipc, toastError]);

  const directoryTarget = activeThreadId ? sessionTarget(activeThreadId) : independentTarget;
  const client = useQueryClient();
  const location = useQuery({
    queryKey: [...queryKeys.location(directoryTarget), activeThreadId ? null : draft?.input.submissionId],
    queryFn: () => ipc.resolveTarget(directoryTarget),
    enabled: !project && (!!activeThreadId || !!draft?.recovery),
    retry: false,
  });
  const projectLocation = useProjectLocationQuery(project);
  // Preview the next turn without changing the active turn's steering model
  // or persisting the new project's defaults as explicit thread options.
  const live = targetReplica?.snapshot;
  const previewPrimary = project && live?.projectId === project.id && !live.readOnly
    && !isActiveTurnStatus(live.status) && !live.activeTurnId
    && live.folderRevision != null && live.folderRevision !== project.folderRevision
    && live.projectCwd !== primaryPath(project);
  const preview = useCodexDefaultsQuery(
    previewPrimary ? projectTarget(project.id) : null,
    project?.folderRevision,
  );
  const relocate = async () => {
    try {
      const path = await ipc.dialogPickDirectory();
      if (!path) return;
      await ipc.directoryRelocate(directoryTarget, path, activeThreadId ? undefined : draft?.input.submissionId);
      await Promise.all([
        invalidateLocations(client),
        client.invalidateQueries({ queryKey: queryKeys.draft(independentTarget) }),
      ]);
      useAppStore.getState().showToast(t("directory.located"), "success");
    } catch (error) {
      toastError(error);
    }
  };
  const folder = activeThreadId || draft?.recovery ? location.data?.cwd : undefined;
  const independentFolder = !project && folder ? {
    directoryPath: folder,
    onRelocate: () => void relocate(),
    onOpenFolder: () => void ipc.shellOpenPath(directoryTarget).catch(toastError),
  } : {};

  if (activeSubagent) {
    if (!targetReplica) {
      return (
        <ThreadAutoOpen
          key={`subagent:${activeSubagent.childThreadId}`}
          mode="subagent"
          targetId={activeSubagent.childThreadId}
          parentId={activeSubagent.parentThreadId}
          title={t("thread.subagent")}
          onBack={useAppStore.getState().closeSubagent}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
          actions={actions}
        />
      );
    }
    return (
      <SubagentView
        replica={targetReplica}
        sidebarVisible={sidebarVisible}
        onShowSidebar={showSidebar}
        onBack={() => useAppStore.getState().closeSubagent()}
        onOpenSubagent={(childId) =>
          void actions
            .openSubagent(targetReplica.snapshot.threadId, childId)
            .catch(toastError)
        }
        onOpenUrl={openUrl}
      />
    );
  }

  if (activeThreadId) {
    const origin = currentSession?.session.forkedFrom;
    const forkSource = origin ? sessions.find(({ session }) => session.threadId === origin && !session.missing) : undefined;
    const sourceLink = forkSource ? {
      forkSource,
      onOpenSource: () => actions.selectThread(
        forkSource.session.projectId, forkSource.session.threadId, currentSession?.session.forkPosition ?? undefined,
      ),
    } : {};
    if (currentSession?.session.missing) {
      return (
        <MissingThreadPane
          title={
            currentSession.title || t("sidebar.missing")
          }
          projectName={project?.displayName ?? t("sidebar.independent")}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
          onCleanup={() => onRequestCleanupThread(activeThreadId, currentSession.title)}
        />
      );
    }
    if (currentSession?.session.archivedAt != null) {
      return (
        <ArchivedThreadPane
          key={activeThreadId}
          {...sourceLink}
          session={currentSession}
          archivedAt={currentSession.session.archivedAt}
          onOpenUrl={openUrl}
          project={project}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
          onOpenFolder={() => void actions.ipc.shellOpenPath(sessionTarget(activeThreadId)).catch(toastError)}
          {...independentFolder}
          onUnarchive={() => void actions.unarchiveThread(activeThreadId).catch(toastError)}
          onDelete={() => onRequestDeleteThread(activeThreadId, currentSession.title)}
        />
      );
    }
    // A history visit to an archive must never resume a runtime while the
    // session list is refreshing or unavailable.
    if (destination?.kind === "archived" && !currentSession) return <TimelineLoading />;
    if (!targetReplica) {
      return (
        <ThreadAutoOpen
          key={`thread:${activeThreadId}`}
          mode="thread"
          onRelocate={!project ? relocate : undefined}
          path={folder}
          targetId={activeThreadId}
          title={currentSession?.title || t("thread.loading")}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
          actions={actions}
        />
      );
    }

    const snapshot = targetReplica.snapshot;
    const session = currentSession;
    const composerSnapshot = previewPrimary && preview.data ? {
      ...snapshot,
      effectiveModel: snapshot.options.model ?? preview.data.model,
      effectiveReasoningEffort: snapshot.options.thinking ?? preview.data.thinking,
      codexApprovalPreset: preview.data.approvalPreset,
    } : snapshot;

    return (
      <div className="flex h-full min-h-0 flex-col bg-canvas">
        <ThreadHeader
          snapshot={snapshot}
          session={session}
          {...sourceLink}
          project={project}
          onOpenFolder={() => void actions.ipc.shellOpenPath(sessionTarget(activeThreadId)).catch(toastError)}
          {...independentFolder}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
        />

        <div className="thread-column space-y-2 pt-3 empty:hidden">
          <ProjectFolderNotice
            location={projectLocation.data}
            onOpenProjectSettings={onOpenProjectSettings}
          />
          {snapshot.lastInterrupted ? (
            <Banner tone="info">{t("thread.lastInterrupted")}</Banner>
          ) : null}
          {targetReplica.lastError ? (
            <Banner
              tone="error"
              action={
                <Button size="sm" variant="ghost" icon={RefreshCw}
                  onClick={() => void actions.resyncThread(snapshot.threadId).catch(toastError)}>
                  {t("thread.refreshHistory")}
                </Button>
              }
              onDismiss={() => useThreadStore.getState().clearError(snapshot.threadId)}
              dismissLabel={t("thread.errorDismiss")}
            >
              {codexNotice(targetReplica.lastError, t)}
            </Banner>
          ) : null}
          {targetReplica.notice ? (
            <Banner
              tone="info"
              onDismiss={() => useThreadStore.getState().clearNotice(snapshot.threadId)}
              dismissLabel={t("thread.noticeDismiss")}
            >
              {codexNotice(targetReplica.notice.message, t, targetReplica.notice.willRetry)}
            </Banner>
          ) : null}
        </div>

        <Timeline
          key={snapshot.threadId}
          visit={{ threadId: snapshot.threadId, saved: session?.session.readingState ?? null }}
          onCopyToDraft={snapshot.readOnly ? undefined : (message) => composer.current?.appendMessage(message)}
          onReference={snapshot.readOnly ? undefined : (row) => composer.current?.addReference({
            ...row, threadId: snapshot.threadId, title: snapshot.title || session?.title || "",
            titleIsExplicit: !!snapshot.title?.trim(),
            projectName: project?.displayName ?? null,
          })}
          snapshot={snapshot}
          onFork={snapshot.readOnly ? undefined : (point) => actions.forkThread(snapshot.threadId, point)}
          onRefreshHistory={() => actions.resyncThread(snapshot.threadId)}
          forkBusy={isActiveTurnStatus(snapshot.status) || !!snapshot.activeTurnId || snapshot.pendingRequests.length > 0}
          sharedFolder={snapshot.directoryId != null}
          onOpenSubagent={(childThreadId) =>
            void actions.openSubagent(snapshot.threadId, childThreadId).catch(toastError)
          }
          onRespond={(requestId, response) =>
            actions.respondPending(snapshot.threadId, requestId, response)
          }
          onOpenUrl={openUrl}
        />

        {!snapshot.readOnly ? (
          <Composer
            key={`thread:${snapshot.threadId}`}
            ref={composer}
            projectName={project?.displayName}
            target={sessionTarget(snapshot.threadId)}
            draft={draft}
            snapshot={composerSnapshot}
            defaultsPending={Boolean(previewPrimary && preview.isPending)}
            models={models}
            collaborationModes={collaborationModes}
            defaultApprovalPreset={defaultApprovalPreset}
            multiRoot={Boolean(project && project.folders.length > 1)}
            folderRevision={project?.folderRevision ?? snapshot.folderRevision ?? undefined}
          />
        ) : null}
      </div>
    );
  }

  const target = project ? projectTarget(project.id) : independentTarget;
  const recovery = draft?.recovery;
  const reviewThread = recovery?.phase === "uncertain" ? recovery.threadId : null;
  const path = project ? primaryPath(project) : recovery ? folder : null;

  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <ThreadHeader
        project={project}
        sidebarVisible={sidebarVisible}
        onShowSidebar={showSidebar}
        onOpenFolder={project ? () => void ipc.shellOpenPath(target).catch(toastError) : undefined}
        {...(recovery ? independentFolder : {})}
      />
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto py-8">
        {project ? (
          <div className="thread-column mb-3 empty:hidden">
            <ProjectFolderNotice
              location={projectLocation.data}
              onOpenProjectSettings={onOpenProjectSettings}
            />
          </div>
        ) : null}
        <div className="my-auto pb-[6vh]">
          <div className="mb-7 text-center">
            <RelayMark className="mx-auto size-11" />
            <h2 className="mt-4 text-2xl font-semibold tracking-tight">{t("timeline.emptyTitle")}</h2>
            <p className="mx-auto mt-2 flex max-w-[80%] items-center justify-center gap-2 text-[13px] text-muted">
              <Folder className="size-4 shrink-0" aria-hidden="true" />
              <span className="truncate" title={path ?? undefined}>{path ?? t("directory.onSend")}</span>
            </p>
          </div>
          {!project && recovery && (
            <div className="thread-column mb-3">
              <Banner tone="info">
                {recovery.phase === "uncertain" ? t("error.deliveryUncertain")
                  : recovery.phase === "starting" ? t("error.startUncertain")
                  : recovery.phase === "reserved" ? t("directory.reserved") : t("directory.retry")}
                {reviewThread && (
                  <Button size="sm" variant="ghost" onClick={() => actions.selectThread(null, reviewThread)}>
                    {t("directory.review")}
                  </Button>
                )}
                {recovery.phase === "reserved" && (
                  <Button size="sm" variant="ghost" onClick={() => void relocate()}>{t("directory.locate")}</Button>
                )}
              </Banner>
            </div>
          )}
          <Composer
            key={`draft:${project?.id ?? "independent"}`}
            projectName={project?.displayName}
            target={target}
            snapshot={null}
            draft={draft}
            defaults={defaults}
            defaultsPending={defaultsPending}
            models={models}
            collaborationModes={collaborationModes}
            defaultApprovalPreset={defaultApprovalPreset}
            multiRoot={Boolean(project && project.folders.length > 1)}
            folderRevision={project?.folderRevision}
          />
        </div>
      </div>
    </div>
  );
}

function ThreadAutoOpen({
  mode,
  onRelocate,
  path,
  targetId,
  parentId,
  title,
  onBack,
  sidebarVisible,
  onShowSidebar,
  actions,
}: {
  mode: "thread" | "subagent";
  onRelocate?: () => Promise<void>;
  path?: string;
  targetId: string;
  parentId?: string;
  title: string;
  onBack?: () => void;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
  actions: ReturnType<typeof useThreadActions>;
}) {
  const { t } = useI18n();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(true);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        if (mode === "subagent" && parentId) {
          await actions.openSubagent(parentId, targetId);
        } else {
          await actions.openThread(targetId);
        }
      } catch (cause) {
        if (!cancelled) setError(errorMessage(cause, t));
      } finally {
        if (!cancelled) setBusy(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [actions, attempt, mode, parentId, t, targetId]);

  return (
    <ThreadLoadingPane
      title={title}
      error={error}
      onRelocate={onRelocate}
      path={path}
      loading={busy}
      onRetry={() => {
        setError(null);
        setBusy(true);
        setAttempt((value) => value + 1);
      }}
      onBack={onBack}
      sidebarVisible={sidebarVisible}
      onShowSidebar={onShowSidebar}
    />
  );
}

function ThreadLoadingPane({
  title,
  error,
  loading,
  onRelocate,
  path,
  onRetry,
  onBack,
  sidebarVisible,
  onShowSidebar,
}: {
  title: string;
  error: string | null;
  loading: boolean;
  onRelocate?: () => Promise<void>;
  path?: string;
  onRetry: () => void;
  onBack?: () => void;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <header className="flex h-16 shrink-0 items-center gap-2 px-7">
        <NavigationButtons />
        {!sidebarVisible ? (
          <Button
            variant="ghost"
            size="icon"
            aria-label={t("thread.sidebarHidden")}
            onClick={onShowSidebar}
          >
            <ChevronRight className="h-4 w-4" aria-hidden="true" />
          </Button>
        ) : null}
        {onBack ? (
          <Button variant="ghost" size="sm" onClick={onBack}>
            {t("thread.backToParent")}
          </Button>
        ) : null}
        <h1 className="min-w-0 flex-1 truncate text-[14px] font-semibold">{title}</h1>
      </header>
      <div className="flex flex-1 flex-col items-center justify-center px-6 text-center">
        {error ? (
          <>
            <MessageSquare className="h-6 w-6 text-danger" aria-hidden="true" />
            <h2 className="mt-3 text-sm font-semibold">{t("thread.loadError")}</h2>
            <p className="mt-1 max-w-md text-xs text-muted">{error}</p>
            {onRelocate && (
              <>
                <p className="mt-2 break-all text-xs text-muted">{path}</p>
                <Button variant="ghost" size="sm" onClick={() => void onRelocate()}>{t("directory.locate")}</Button>
              </>
            )}
            <Button variant="secondary" icon={RefreshCw} className="mt-4" onClick={onRetry}>
              {t("common.retry")}
            </Button>
          </>
        ) : (
          <>
            <Spinner className="h-5 w-5 text-accent" />
            <div className="mt-2 text-xs text-muted">
              {loading ? t("thread.loading") : t("app.loading")}
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function ArchivedThreadPane({
  session,
  archivedAt,
  onOpenUrl,
  ...header
}: {
  session: SessionSummary;
  archivedAt: number;
  forkSource?: SessionSummary;
  onOpenSource?: () => void;
  onOpenUrl: (url: string) => void;
  project: Project | null;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
  directoryPath?: string;
  onRelocate?: () => void;
  onOpenFolder: () => void;
  onUnarchive: () => void;
  onDelete: () => void;
}) {
  const { t } = useI18n();
  const history = useArchivedHistoryQuery(session.session.threadId, archivedAt);

  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <ThreadHeader session={session} {...header} />
      {history.isPending ? (
        <TimelineLoading />
      ) : history.isError ? (
        <div role="alert" className="m-auto max-w-md space-y-3 px-6 text-center">
          <h2 className="font-semibold">{t("thread.loadError")}</h2>
          <p className="text-sm text-muted">{errorMessage(history.error, t)}</p>
          <Button icon={RefreshCw} onClick={() => void history.refetch()}>{t("common.retry")}</Button>
        </div>
      ) : history.data.items.length ? (
        <Timeline
          visit={{ threadId: session.session.threadId, saved: session.session.readingState, archived: true }}
          snapshot={{ ...history.data, pendingRequests: [], activeTurnId: null, goal: null }}
          onOpenUrl={onOpenUrl}
        />
      ) : (
        <p className="m-auto text-sm text-muted">{t("thread.archiveEmpty")}</p>
      )}
    </div>
  );
}

function MissingThreadPane({
  title,
  projectName,
  sidebarVisible,
  onShowSidebar,
  onCleanup,
}: {
  title: string;
  projectName: string;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
  onCleanup: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <header className="flex h-16 shrink-0 items-center gap-2 px-7">
        <NavigationButtons />
        {!sidebarVisible ? (
          <Button
            variant="ghost"
            size="icon"
            aria-label={t("thread.sidebarHidden")}
            title={t("thread.sidebarHidden")}
            onClick={onShowSidebar}
          >
            <ChevronRight className="h-4 w-4" aria-hidden="true" />
          </Button>
        ) : null}
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-[14px] font-semibold">{title}</h1>
          <div className="truncate text-[10px] text-muted">{projectName}</div>
        </div>
      </header>
      <div className="flex flex-1 flex-col items-center justify-center px-6 text-center">
        <div className="flex h-14 w-14 items-center justify-center text-warning">
          <FileWarning className="h-6 w-6" aria-hidden="true" />
        </div>
        <h2 className="mt-4 text-base font-semibold">{t("sidebar.missing")}</h2>
        <p className="mt-2 max-w-md text-sm leading-relaxed text-muted">
          {t("sidebar.cleanupBody")}
        </p>
        <Button variant="primary" className="mt-5" onClick={onCleanup}>
          {t("sidebar.menu.cleanup")}
        </Button>
      </div>
    </div>
  );
}

function SubagentView({
  replica,
  sidebarVisible,
  onShowSidebar,
  onBack,
  onOpenSubagent,
  onOpenUrl,
}: {
  replica: ThreadReplica;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
  onBack: () => void;
  onOpenSubagent: (childThreadId: string) => void;
  onOpenUrl: (url: string) => void;
}) {
  const { t } = useI18n();
  const { snapshot } = replica;
  const parent = useThreadStore((state) => snapshot.parentThreadId
    ? state.threads[snapshot.parentThreadId]?.snapshot : undefined);
  const details = parent && agentDetails(parent.items).get(snapshot.threadId);
  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <ThreadHeader
        snapshot={snapshot.title ? snapshot : { ...snapshot, title: details?.name ?? snapshot.threadId }}
        sidebarVisible={sidebarVisible}
        onShowSidebar={onShowSidebar}
        onBackToParent={onBack}
      />
      {details && <div className="thread-column max-h-36 space-y-1 overflow-auto break-words border-b border-line pb-3 text-xs text-ink-soft">
        {details.status && <div className="font-medium">{details.name || snapshot.title || snapshot.threadId} · {details.status}</div>}
        {details.task && <p className="whitespace-pre-wrap">{t("timeline.subagentPrompt")} · {details.task}</p>}
        {details.summary && <p className="whitespace-pre-wrap">{details.summary}</p>}
      </div>}
      <Timeline
        key={replica.snapshot.threadId}
        snapshot={replica.snapshot}
        onOpenSubagent={onOpenSubagent}
        onOpenUrl={onOpenUrl}
      />
    </div>
  );
}
