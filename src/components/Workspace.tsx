import { Activity, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";

import { flushTarget } from "../hooks/useComposerInput";
import { useDeletionReview, useRecoverUnsent } from "../hooks/useDeletionReview";
import { UnsentReview } from "./UnsentReview";
import { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { independentTarget, projectTarget, sessionTarget, sessionScope, targetKey } from "../lib/conversations";
import { errorMessage } from "../lib/errors";
import { useIpc } from "../lib/ipc/context";
import type { Project, ProjectRestoreCandidate, SessionSummary } from "../lib/ipc";
import {
  cacheSession,
  queryKeys,
  useCodexDefaultsQuery,
  useCollaborationModesQuery,
  useDraftQuery,
  useModelsQuery,
  useProjectsQuery,
  useSessionsQuery,
} from "../lib/queries";
import { matchesSidebarFilter, revealThread } from "../lib/sidebar";
import { useAppStore } from "../stores/appStore";
import { itemPosition, updateReading } from "../stores/reading";
import { projectBusy, useThreadStore } from "../stores/threadStore";
import { ConversationSearch } from "./ConversationSearch";
import { Sidebar } from "./Sidebar";
import { ThreadExportProvider } from "./ThreadExportModal";
import { ThreadPane } from "./ThreadPane";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";
import { ConfirmModal, TextPromptModal } from "./ui/Dialogs";
import { ProjectSettingsModal } from "./ProjectSettingsModal";

type PromptState =
  | { kind: "project"; project: Project }
  | { kind: "thread"; threadId: string; currentTitle: string }
  | null;

type ConfirmState =
  | { kind: "removeProject"; project: Project }
  | { kind: "deleteThread"; threadId: string; title: string }
  | { kind: "cleanupThread"; threadId: string; title: string }
  | null;

function restorableSession(sessions: SessionSummary[] | undefined, threadId: string | null) {
  return sessions?.find(({ session }) =>
    session.threadId === threadId && !session.missing,
  )?.session;
}

export function Workspace({ dark = false }: { dark?: boolean }) {
  return (
    <ThreadExportProvider>
      <WorkspaceContent dark={dark} />
    </ThreadExportProvider>
  );
}

function WorkspaceContent({ dark }: { dark: boolean }) {
  const { t, locale } = useI18n();
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const actions = useThreadActions();

  const settings = useAppStore((state) => state.settings);
  const activeProjectId = useAppStore((state) => state.activeProjectId);
  const activeThreadId = useAppStore((state) => state.activeThreadId);
  const sidebarVisible = useAppStore((state) => state.sidebarVisible);
  const searchOpen = useAppStore((state) => state.searchOpen);
  const filterText = useAppStore((state) => state.filterText);
  const layout = useAppStore((state) => state.sidebarLayout);
  const draftKeys = useQuery({
    queryKey: queryKeys.draftTargets,
    queryFn: () => ipc.draftsListTargets(),
    staleTime: Infinity,
  });
  const edits = useAppStore((state) => state.drafts);
  const drafts = useMemo(() => ({
    ...Object.fromEntries((draftKeys.data ?? []).map((target) => [targetKey(target), true])),
    ...edits,
  }), [draftKeys.data, edits]);
  const unreadThreads = useAppStore((state) => state.unreadThreads);
  const submitting = useAppStore((state) => state.submittingTargets);
  const threads = useThreadStore((state) => state.threads);

  const [addingProject, setAddingProject] = useState(false);
  const [restoreChoice, setRestoreChoice] = useState<{
    path: string;
    candidates: ProjectRestoreCandidate[];
  } | null>(null);
  const [prompt, setPrompt] = useState<PromptState>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [openingNotification, setOpeningNotification] = useState(false);
  const [settingsProjectId, setSettingsProjectId] = useState<number | null>(null);
  const navigationRevision = useAppStore((state) => state.navigationRevision);
  const restoredRef = useRef(false);
  const [trashPath, setTrashPath] = useState<string>();
  const deleteId = confirm?.kind === "deleteThread" ? confirm.threadId : null;
  const cleanupId = confirm?.kind === "cleanupThread" ? confirm.threadId : undefined;
  const review = useDeletionReview(confirm && "threadId" in confirm ? [confirm.threadId] : [], { missing: !!cleanupId });
  const recovery = useRecoverUnsent(cleanupId);
  const projectLocked = confirm?.kind === "removeProject" && projectBusy(confirm.project.id, threads, submitting);
  const trash = useQuery({
    queryKey: ["trash-candidate", deleteId],
    queryFn: () => ipc.trashCandidate(deleteId!),
    enabled: !!deleteId,
    gcTime: 0,
    retry: false,
  });
  const restoredThreadRef = useRef(false);
  const restoreRevisionRef = useRef(0);
  const actionsRef = useRef(actions);
  const projectsQuery = useProjectsQuery();
  const modelsQuery = useModelsQuery();
  const modesQuery = useCollaborationModesQuery();
  const projects = useMemo(() => projectsQuery.data ?? [], [projectsQuery.data]);

  const sessionQueries = useQueries({
    queries: projects.map((project) => ({
      queryKey: queryKeys.sessions(sessionScope(project.id)),
      queryFn: () => ipc.sessionsList(sessionScope(project.id), true),
    })),
  });

  const sessionsByProject = useMemo(() => {
    const result: Record<number, SessionSummary[]> = {};
    projects.forEach((project, index) => {
      result[project.id] = sessionQueries[index]?.data ?? [];
    });
    return result;
  }, [projects, sessionQueries]);

  const activeProject = projects.find((project) => project.id === activeProjectId) ?? null;
  const settingsProject = settingsProjectId == null
    ? null
    : projects.find((project) => project.id === settingsProjectId) ?? null;
  const activeProjectIndex = projects.findIndex((project) => project.id === activeProjectId);
  const independent = useSessionsQuery(sessionScope(null));
  const restoringIndependent = navigationRevision === 0 && activeProjectId == null && settings?.lastProjectId == null && !!settings?.lastThreadId;
  // A notification can select a project before projectsList has populated the sidebar.
  const outsideSidebar = useSessionsQuery(sessionScope(activeProjectId),
    activeProjectId != null && activeProjectIndex < 0 && !!activeThreadId);
  const activeSessions = activeProjectIndex >= 0
    ? sessionQueries[activeProjectIndex]?.data
    : activeProjectId == null ? independent.data : outsideSidebar.data;
  const draftTarget = activeThreadId ? sessionTarget(activeThreadId) : activeProjectId != null ? projectTarget(activeProjectId)
    : navigationRevision > 0 ? independentTarget : null;
  const destination = useAppStore((state) => state.destination);
  const selectedRow = activeSessions?.find(({ session }) => session.threadId === activeThreadId);
  const selected = selectedRow?.session;
  const archived = selected ? selected.archivedAt != null : destination?.kind === "archived";
  const draftQuery = useDraftQuery(archived || selected?.missing ? null : draftTarget);
  // A preview may still have a live replica. Guard its first editable draft
  // by thread ID even if the user reselects it or leaves and comes back.
  const [previews, setPreviews] = useState<ReadonlySet<string>>(() => new Set());
  const previewed = !!activeThreadId && previews.has(activeThreadId);
  const waitingForRestore = previewed && !archived && !selected?.missing &&
    (draftQuery.isFetching || !draftQuery.isSuccess);
  const guardDraft = archived || waitingForRestore;
  if (activeThreadId && previewed !== guardDraft) {
    const next = new Set(previews);
    if (guardDraft) next.add(activeThreadId);
    else next.delete(activeThreadId);
    setPreviews(next);
  }
  const defaultsQuery = useCodexDefaultsQuery(activeThreadId == null ? draftTarget : null, activeProject?.folderRevision);

  useLayoutEffect(() => {
    actionsRef.current = actions;
  }, [actions]);

  // Recheck the filter on navigation, restore or rename. Typing a filter
  // is allowed to hide the current selection until one of those changes.
  useLayoutEffect(() => {
    if (!activeThreadId || archived) return;
    const app = useAppStore.getState();
    const filter = app.filterText.trim().toLowerCase();
    if (filter && !matchesSidebarFilter(selectedRow?.title ?? "", activeProject?.displayName, filter)) {
      app.setFilterText("");
    }
  }, [activeProject?.displayName, activeThreadId, archived, selectedRow?.title]);

  useLayoutEffect(() => {
    if (!selected || selected.missing || !destination || !("threadId" in destination)) return;
    const kind = archived ? "archived" : "session";
    const app = useAppStore.getState();
    if (destination.kind === kind || app.destination !== destination) return;
    app.navigate({ ...destination, kind }, "replace");
    if (!archived) {
      const next = revealThread(app.sidebarLayout, selected.projectId, selected.pinOrder != null);
      if (next) actions.updateLayout(next);
    }
  }, [actions, archived, destination, selected]);

  const handleError = (error: unknown) => {
    useAppStore.getState().showToast(errorMessage(error, t), "error");
  };

  useEffect(() => {
    if (openingNotification || restoredRef.current || projectsQuery.isLoading || !settings) return;
    if (navigationRevision > 0 || activeThreadId || activeProjectId != null) {
      restoredRef.current = true;
      return;
    }
    if (restoringIndependent) {
      if (!independent.data && !independent.isError) return;
      const last = restorableSession(independent.data, settings.lastThreadId);
      if (last) {
        restoredRef.current = true;
        restoredThreadRef.current = true;
        actionsRef.current.selectThread(null, last.threadId, undefined, true);
        return;
      }
    }
    if (projects.length === 0 || settings.lastIndependentDraft) {
      useAppStore.getState().setActiveProjectId(null);
      restoredRef.current = true;
      return;
    }
    const last = projects.find((project) => project.id === settings.lastProjectId);
    const selected = last ?? projects[0];
    useAppStore.getState().setActiveProjectId(selected.id);
    restoreRevisionRef.current = useAppStore.getState().navigationRevision;
    restoredRef.current = true;
  }, [activeProjectId, activeThreadId, independent.data, independent.isError, navigationRevision, openingNotification, projects, projectsQuery.isLoading, restoringIndependent, settings]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    let request = 0;
    void ipc
      .subscribeOpenThread((threadId) => {
        // Automatic startup selection must not invalidate an explicit click.
        setOpeningNotification(true);
        const current = ++request;
        const { navigationRevision } = useAppStore.getState();
        void ipc.sessionsGet(threadId).then((session) => {
          if (!active || current !== request || useAppStore.getState().navigationRevision !== navigationRevision) return;
          if (session.threadId !== threadId) return;
          useAppStore.getState().setFilterText("");
          cacheSession(queryClient, session);
          actionsRef.current.selectThread(session.projectId, session.threadId);
        }).catch(() => {
          // The session may have been removed since the notification was sent.
        }).finally(() => {
          if (active && current === request) setOpeningNotification(false);
        });
      })
      .then((cleanup) => {
        if (active) unlisten = cleanup;
        else cleanup();
      });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [ipc, queryClient]);

  useEffect(() => {
    if (openingNotification || restoredThreadRef.current || !settings || activeProjectId == null) return;
    if (!activeSessions) return;
    restoredThreadRef.current = true;
    // The user may have chosen a new draft while the initial session list loaded.
    if (activeThreadId != null || useAppStore.getState().navigationRevision !== restoreRevisionRef.current) return;
    if (settings.lastProjectId !== activeProjectId || !settings.lastThreadId) return;
    const target = restorableSession(activeSessions, settings.lastThreadId);
    if (target) actionsRef.current.selectThread(activeProjectId, target.threadId, undefined, true);
  }, [activeProjectId, activeThreadId, activeSessions, openingNotification, settings]);

  const handleAddProject = async (restore?: { path: string; projectId: number }) => {
    if (addingProject) return;
    setAddingProject(true);
    try {
      const path = restore?.path ?? await ipc.dialogPickDirectory();
      if (!path) return;
      const result = await actions.addProject(path, restore?.projectId ?? null);
      setRestoreChoice(result.kind === "chooseRestore" ? { path, candidates: result.candidates } : null);
    } catch (error) {
      setRestoreChoice(null);
      handleError(error);
    } finally {
      setAddingProject(false);
    }
  };

  const handleRenameProject = async (project: Project, value: string) => {
    await ipc.projectsRename(project.id, value);
    await queryClient.invalidateQueries({ queryKey: queryKeys.projects });
    useAppStore.getState().showToast(t("sidebar.projectRenamed"), "success");
  };

  const handleRenameThread = async (threadId: string, value: string) => {
    await actions.renameThread(threadId, value);
  };

  const handleRemoveProject = async (project: Project) => {
    const removedSessions = sessionsByProject[project.id] ?? [];
    await Promise.all([
      flushTarget(ipc, projectTarget(project.id)),
      ...removedSessions.map(({ session }) => flushTarget(ipc, sessionTarget(session.threadId))),
    ]);
    await ipc.projectsRemove(project.id);
    if (settingsProjectId === project.id) setSettingsProjectId(null);
    for (const summary of removedSessions) {
      useThreadStore.getState().removeThread(summary.session.threadId);
    }
    await queryClient.invalidateQueries({ queryKey: queryKeys.projects });
    const remaining = projects.filter((item) => item.id !== project.id);
    if (useAppStore.getState().activeProjectId === project.id) {
      if (remaining[0]) {
        actions.selectProject(remaining[0].id);
      } else {
        useAppStore.getState().setActiveProjectId(null);
        actions.persistSettings({ clearLastProject: true, clearLastThread: true });
      }
    }
    useAppStore.getState().forget((target) => "projectId" in target && target.projectId === project.id);
    useAppStore.getState().showToast(t("sidebar.projectRemoved"), "success");
  };

  return (
    <div className="relative flex h-full min-h-0 overflow-hidden bg-canvas">
      {searchOpen && <ConversationSearch projects={projects} />}
      <Activity mode={sidebarVisible ? "visible" : "hidden"}>
        <Sidebar
          projects={projects}
          independentSessions={independent.data?.filter(({ session }) => session.projectId == null) ?? []}
          onOpenThreadFolder={(id) => void ipc.shellOpenPath(sessionTarget(id)).catch(handleError)}
          sessionsByProject={sessionsByProject}
          activeProjectId={activeProjectId}
          activeThreadId={activeThreadId}
          threadStates={threads}
          unreadThreads={unreadThreads}
          drafts={drafts}
          onJumpToPending={(projectId, id) => actions.selectThread(projectId, id, "bottom")}
          onMarkRead={({ session }, read) => {
            const { threadId, readingState } = session;
            const latest = threads[threadId]?.snapshot.items.at(-1);
            updateReading(ipc, threadId, read
              ? { manualUnread: false, autoUnread: false, firstUnread: undefined, lastRead: itemPosition(latest) }
              : { manualUnread: true }, readingState);
          }}
          filterText={filterText}
          layout={layout}
          onLayout={actions.updateLayout}
          onChangeOrder={async (change) => {
            try {
              await ipc.sidebarChange(change);
              const app = useAppStore.getState();
              if (change.kind === "pin" && app.activeThreadId === change.threadId) {
                const next = revealThread(app.sidebarLayout, app.activeProjectId, change.pinned);
                if (next) actions.updateLayout(next);
              }
              if (change.kind === "moveProject") {
                await queryClient.invalidateQueries({ queryKey: queryKeys.projects });
              } else if (change.kind === "pin") {
                await queryClient.invalidateQueries({
                  queryKey: ["sessions"],
                  predicate: (query) => queryClient.getQueryData<SessionSummary[]>(query.queryKey)
                    ?.some(({ session }) => session.threadId === change.threadId) ?? false,
                }, { cancelRefetch: false });
              }
              // A pin move can span owners. The store publishes sessionsChanged
              // for precisely the scopes whose ranks changed.
              return true;
            } catch (error) {
              handleError(error);
              return false;
            }
          }}
          onBatch={async (action, threadId) => {
            if (action === "archive") return actions.archiveThread(threadId, true);
            if (action === "restore") return actions.unarchiveThread(threadId, true);
            await actions.deleteThread(threadId, { onlyIfIdle: true, quiet: true });
            return false;
          }}
          projectsLoading={projectsQuery.isLoading}
          addingProject={addingProject}
          onFilterTextChange={useAppStore.getState().setFilterText}
          onAddProject={() => void handleAddProject()}
          onSelectProject={actions.selectProject}
          onSelectThread={actions.selectThread}
          onNewThread={actions.newThread}
          onRenameProject={(project) => setPrompt({ kind: "project", project })}
          onOpenProjectSettings={(project) => setSettingsProjectId(project.id)}
          onRemoveProject={(project) => setConfirm({ kind: "removeProject", project })}
          onOpenProjectFolder={(project) => void ipc.shellOpenPath(projectTarget(project.id)).catch(handleError)}
          onRenameThread={(_, session) =>
            setPrompt({
              kind: "thread",
              threadId: session.session.threadId,
              currentTitle: session.title,
            })
          }
          onForkThread={(_, session) =>
            void actions.forkThread(session.session.threadId).catch(handleError)
          }
          onArchiveThread={(_, session) =>
            void actions.archiveThread(session.session.threadId).catch(handleError)
          }
          onDeleteThread={(_, session) =>
            setConfirm({
              kind: "deleteThread",
              threadId: session.session.threadId,
              title: session.title,
            })
          }
          onInterruptThread={(_, session) =>
            void actions.interrupt(session.session.threadId).catch(handleError)
          }
          onCleanupThread={(_, session) =>
            setConfirm({
              kind: "cleanupThread",
              threadId: session.session.threadId,
              title: session.title,
            })
          }
          dark={dark}
          onToggleTheme={() => actions.persistSettings({ theme: dark ? "light" : "dark" })}
          onHideSidebar={() => {
            useAppStore.getState().setSidebarVisible(false);
            actions.persistSettings({ sidebarVisible: false });
          }}
          onOpenSettings={() => useAppStore.getState().setSettingsOpen(true)}
        />
      </Activity>

      <main className="relative min-w-0 flex-1">
        {waitingForRestore ? (
          <div role="status" className="flex h-full items-center justify-center gap-2 text-sm text-muted">
            {draftQuery.isError ? <>
              {errorMessage(draftQuery.error, t)}
              <Button onClick={() => void draftQuery.refetch()}>{t("common.retry")}</Button>
            </> : t("thread.loading")}
          </div>
        ) : (activeThreadId || activeProject || draftTarget?.kind === "newIndependent") && (
          <ThreadPane
            project={activeProject}
            sessions={activeSessions ?? []}
            models={modelsQuery.isPending ? undefined : modelsQuery.data ?? []}
            collaborationModes={modesQuery.isPending ? undefined : modesQuery.data ?? []}
            draft={draftQuery.data}
            defaults={defaultsQuery.data}
            defaultsPending={defaultsQuery.isPending}
            defaultApprovalPreset={settings?.defaultApprovalPreset ?? "codexDefault"}
            actions={actions}
            onRequestDeleteThread={(threadId, title) =>
              setConfirm({ kind: "deleteThread", threadId, title })
            }
            onRequestCleanupThread={(threadId, title) =>
              setConfirm({ kind: "cleanupThread", threadId, title })
            }
            onOpenProjectSettings={activeProject ? () => setSettingsProjectId(activeProject.id) : undefined}
          />
        )}
      </main>

      {settingsProject ? (
        <ProjectSettingsModal
          key={settingsProject.id}
          project={settingsProject}
          foldersLocked={projectBusy(settingsProject.id, threads, submitting)}
          onClose={() => setSettingsProjectId(null)}
        />
      ) : null}

      {restoreChoice ? (
        <Modal
          open
          size="sm"
          title={t("sidebar.restoreProjectTitle")}
          description={t("sidebar.restoreProjectBody")}
          onClose={addingProject ? undefined : () => setRestoreChoice(null)}
          closeLabel={t("common.cancel")}
        >
          <p className="mb-3 break-all text-xs text-muted">{restoreChoice.path}</p>
          <div className="space-y-2">
            {restoreChoice.candidates.map(({ id, displayName, removedAt }) => (
              <Button
                key={id}
                disabled={addingProject}
                className="h-auto w-full flex-col items-start py-2"
                onClick={() => void handleAddProject({ path: restoreChoice.path, projectId: id })}
              >
                <span className="flex w-full gap-1">
                  <span className="truncate" title={displayName}>{displayName}</span>{" "}
                  <span className="shrink-0">· #{id}</span>
                </span>{" "}
                <span className="text-xs font-normal text-muted">
                  {t("sidebar.projectRemovedAt", { date: new Date(removedAt).toLocaleString(locale) })}
                </span>
              </Button>
            ))}
          </div>
        </Modal>
      ) : null}

      {prompt ? (
        <TextPromptModal
        key={prompt.kind === "project" ? `project-${prompt.project.id}` : `thread-${prompt.threadId}`}
        open
        title={
          prompt?.kind === "project"
            ? t("sidebar.renameProjectTitle")
            : t("thread.renameTitle")
        }
        label={
          prompt?.kind === "project"
            ? t("sidebar.renameProjectLabel")
            : t("thread.renameLabel")
        }
        initialValue={
          prompt?.kind === "project" ? prompt.project.displayName : prompt?.currentTitle ?? ""
        }
        confirmLabel={t("common.save")}
        cancelLabel={t("common.cancel")}
        formatError={(error) => errorMessage(error, t)}
        onCancel={() => setPrompt(null)}
        onConfirm={async (value) => {
          if (!prompt) return;
          if (prompt.kind === "project") await handleRenameProject(prompt.project, value);
          else await handleRenameThread(prompt.threadId, value);
        }}
        />
      ) : null}

      {confirm ? (
        <ConfirmModal
        key={
          confirm.kind === "removeProject"
            ? `project-${confirm.project.id}`
            : `${confirm.kind}-${confirm.threadId}`
        }
        open
        title={
          confirm?.kind === "removeProject"
            ? t("sidebar.removeProjectTitle")
            : confirm?.kind === "cleanupThread"
              ? t("sidebar.cleanupTitle")
              : t("sidebar.deleteThreadTitle")
        }
        body={
          confirm?.kind === "removeProject"
            ? t("sidebar.removeProjectBody")
            : confirm?.kind === "cleanupThread"
              ? t("sidebar.cleanupBody")
              : t("sidebar.deleteThreadBody")
        }
        confirmLabel={
          confirm?.kind === "deleteThread"
            ? t("sidebar.deleteThreadAction")
            : confirm?.kind === "cleanupThread"
              ? t("sidebar.menu.cleanup")
              : t("common.remove")
        }
        cancelLabel={t("common.cancel")}
        danger
        disabled={projectLocked || review.busy || review.pending || !!review.error || recovery.isPending}
        formatError={(error) => errorMessage(error, t)}
        onCancel={() => {
          if (recovery.isPending) return;
          setConfirm(null);
          setTrashPath(undefined);
          recovery.reset();
        }}
        onConfirm={async () => {
          if (!confirm) return;
          if (confirm.kind === "removeProject") await handleRemoveProject(confirm.project);
          else await actions.deleteThread(confirm.threadId, {
            cleanupOnly: confirm.kind === "cleanupThread",
            trashPath: trashPath === trash.data ? trashPath : undefined,
          });
        }}
        >
          {projectLocked && <p className="mt-2 text-xs text-warning">{t("sidebar.projectBusy")}</p>}
          {"threadId" in confirm && <>
            <p className="mt-2 break-all text-sm font-medium">{confirm.title || t("sidebar.untitled")}</p>
            <UnsentReview review={review} recovery={cleanupId ? recovery : undefined} />
          </>}
          {deleteId && trash.data && (
            <label className="mt-4 flex items-start gap-2 text-sm">
              <input type="checkbox" className="mt-1" checked={trashPath === trash.data}
                onChange={(event) => setTrashPath(event.target.checked ? trash.data ?? undefined : undefined)} />
              <span>{t("directory.trash")}<span className="block break-all text-xs text-muted">{trash.data}</span></span>
            </label>
          )}
        </ConfirmModal>
      ) : null}
    </div>
  );
}
