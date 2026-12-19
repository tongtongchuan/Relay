import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import {
  ChevronRight,
  FileWarning,
  Folder,
  MessageSquare,
  RefreshCw,
} from "lucide-react";

import type { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type {
  ApprovalPreset,
  CollaborationModeInfo,
  Draft,
  ModelInfo,
  Project,
  SessionSummary,
} from "../lib/ipc";
import { useArchivedHistoryQuery } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore, type ThreadReplica } from "../stores/threadStore";
import { Composer } from "./Composer";
import { ThreadHeader } from "./ThreadHeader";
import type { TimelineProps } from "./Timeline";
import { Banner } from "./ui/Banner";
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
  models: ModelInfo[];
  collaborationModes: CollaborationModeInfo[];
  draft: Draft | null | undefined;
  defaultApprovalPreset: ApprovalPreset;
  actions: ReturnType<typeof useThreadActions>;
  onRequestAddProject: () => void;
  onRequestDeleteThread: (threadId: string, currentTitle: string) => void;
  onRequestCleanupThread: (threadId: string, currentTitle: string) => void;
}

export function ThreadPane({
  project,
  sessions,
  models,
  collaborationModes,
  draft,
  defaultApprovalPreset,
  actions,
  onRequestAddProject,
  onRequestDeleteThread,
  onRequestCleanupThread,
}: ThreadPaneProps) {
  const { t } = useI18n();
  const activeThreadId = useAppStore((state) => state.activeThreadId);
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

  if (!project && !activeThreadId && !activeSubagent) {
    return (
      <div className="flex h-full flex-col items-center justify-center bg-canvas px-6 text-center">
        <div className="flex h-14 w-14 items-center justify-center text-accent">
          <Folder className="h-6 w-6" aria-hidden="true" />
        </div>
        <h1 className="mt-4 text-lg font-semibold tracking-[-0.02em]">
          {t("app.noProjectTitle")}
        </h1>
        <p className="mt-2 max-w-md text-sm leading-relaxed text-muted">
          {t("app.noProjectDescription")}
        </p>
        <Button variant="primary" className="mt-5" onClick={onRequestAddProject}>
          {t("app.addProject")}
        </Button>
      </div>
    );
  }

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
    if (currentSession?.session.missing) {
      return (
        <MissingThreadPane
          title={
            currentSession.title || t("sidebar.missing")
          }
          projectName={project?.displayName ?? ""}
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
          session={currentSession}
          archivedAt={currentSession.session.archivedAt}
          onOpenUrl={openUrl}
          project={project}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
          onOpenFolder={() => project && void actions.ipc.shellOpenPath(project.path).catch(toastError)}
          onUnarchive={() => void actions.unarchiveThread(activeThreadId).catch(toastError)}
          onDelete={() => onRequestDeleteThread(activeThreadId, currentSession.title)}
        />
      );
    }
    if (!targetReplica) {
      return (
        <ThreadAutoOpen
          key={`thread:${activeThreadId}`}
          mode="thread"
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
    const projectId = session?.session.projectId ?? snapshot.projectId ?? project?.id ?? 0;

    return (
      <div className="flex h-full min-h-0 flex-col bg-canvas">
        <ThreadHeader
          snapshot={snapshot}
          session={session}
          project={project}
          onOpenFolder={() => project && void actions.ipc.shellOpenPath(project.path).catch(toastError)}
          sidebarVisible={sidebarVisible}
          onShowSidebar={showSidebar}
        />

        <div className="thread-column space-y-2 pt-3 empty:hidden">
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
              {targetReplica.lastError}
            </Banner>
          ) : null}
          {targetReplica.notice ? (
            <Banner
              tone="info"
              onDismiss={() => useThreadStore.getState().clearNotice(snapshot.threadId)}
              dismissLabel={t("thread.noticeDismiss")}
            >
              {targetReplica.notice}
            </Banner>
          ) : null}
        </div>

        <Timeline
          key={snapshot.threadId}
          snapshot={snapshot}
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
            projectId={projectId}
            snapshot={snapshot}
            models={models}
            collaborationModes={collaborationModes}
            defaultApprovalPreset={defaultApprovalPreset}
            onSend={(text, attachments) =>
              actions.send(snapshot.threadId, text, attachments).then(() => undefined)
            }
            onSteer={(text, attachments, turnId) => actions.steer(snapshot.threadId, text, attachments, turnId)}
            onQueue={(text, attachments, turnId) => actions.queueAdd(snapshot.threadId, text, attachments, turnId)}
            onRemoveQueue={(itemId) => actions.queueRemove(snapshot.threadId, itemId)}
            onCompact={() => actions.compact(snapshot.threadId)}
            onSetOptions={(options) => actions.setOptions(snapshot.threadId, options)}
            onSetGoal={(objective) => actions.setGoal(snapshot.threadId, objective)}
            onClearGoal={() => actions.clearGoal(snapshot.threadId)}
            onStop={() => actions.interrupt(snapshot.threadId)}
            onSearchFiles={(query) => actions.ipc.filesSearch(projectId, query)}
            onPickImage={() => actions.ipc.dialogPickImage()}
            onSaveImage={(fileName, base64) => actions.ipc.attachmentSave(fileName, base64)}
          />
        ) : null}
      </div>
    );
  }

  if (!project) {
    return null;
  }

  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <ThreadHeader
        project={project}
        sidebarVisible={sidebarVisible}
        onShowSidebar={showSidebar}
        onOpenFolder={() => void actions.ipc.shellOpenPath(project.path).catch(toastError)}
      />
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto py-8">
        <div className="my-auto pb-[6vh]">
          <div className="mb-7 text-center">
            <RelayMark className="mx-auto size-11" />
            <h2 className="mt-4 text-2xl font-semibold tracking-tight">{t("timeline.emptyTitle")}</h2>
            <p className="mx-auto mt-2 flex max-w-[80%] items-center justify-center gap-2 text-[13px] text-muted">
              <Folder className="size-4 shrink-0" aria-hidden="true" />
              <span className="truncate" title={project.path}>{project.path}</span>
            </p>
          </div>
          <Composer
            key={`draft:${project.id}`}
            projectId={project.id}
            snapshot={null}
            draft={draft ?? null}
            models={models}
            collaborationModes={collaborationModes}
            defaultApprovalPreset={defaultApprovalPreset}
            onStartThread={async (text, attachments) => {
              await actions.startThread(project.id, text, attachments);
            }}
            onSaveDraft={(text, attachments) => actions.saveDraft(project.id, text, attachments)}
            onClearDraft={() => actions.clearDraft(project.id)}
            onSearchFiles={(query) => actions.ipc.filesSearch(project.id, query)}
            onPickImage={() => actions.ipc.dialogPickImage()}
            onSaveImage={(fileName, base64) => actions.ipc.attachmentSave(fileName, base64)}
          />
        </div>
      </div>
    </div>
  );
}

function ThreadAutoOpen({
  mode,
  targetId,
  parentId,
  title,
  onBack,
  sidebarVisible,
  onShowSidebar,
  actions,
}: {
  mode: "thread" | "subagent";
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
  onRetry,
  onBack,
  sidebarVisible,
  onShowSidebar,
}: {
  title: string;
  error: string | null;
  loading: boolean;
  onRetry: () => void;
  onBack?: () => void;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <header className="flex h-16 shrink-0 items-center gap-2 px-7">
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
  onOpenUrl: (url: string) => void;
  project: Project | null;
  sidebarVisible: boolean;
  onShowSidebar: () => void;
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
      ) : history.data.length ? (
        <Timeline
          snapshot={{ items: history.data, pendingRequests: [], activeTurnId: null }}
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
  return (
    <div className="flex h-full min-h-0 flex-col bg-canvas">
      <ThreadHeader
        snapshot={replica.snapshot}
        sidebarVisible={sidebarVisible}
        onShowSidebar={onShowSidebar}
        onBackToParent={onBack}
      />
      <Timeline
        key={replica.snapshot.threadId}
        snapshot={replica.snapshot}
        onOpenSubagent={onOpenSubagent}
        onOpenUrl={onOpenUrl}
      />
    </div>
  );
}
