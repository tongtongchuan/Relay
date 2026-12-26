import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQueries, useQueryClient } from "@tanstack/react-query";
import { PanelLeftOpen } from "lucide-react";

import { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { projectTarget, sessionScope } from "../lib/conversations";
import { errorMessage } from "../lib/errors";
import { useIpc } from "../lib/ipc/context";
import type { Project, ProjectRestoreCandidate, SessionSummary } from "../lib/ipc";
import {
  cacheNotificationSession,
  queryKeys,
  useCodexDefaultsQuery,
  useCollaborationModesQuery,
  useDraftQuery,
  useModelsQuery,
  useProjectsQuery,
  useSessionsQuery,
} from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { Sidebar } from "./Sidebar";
import { ThreadPane } from "./ThreadPane";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";
import { ConfirmModal, TextPromptModal } from "./ui/Dialogs";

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
    session.threadId === threadId && !session.missing && session.archivedAt == null,
  )?.session;
}

export function Workspace({ dark = false }: { dark?: boolean }) {
  const { t, locale } = useI18n();
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const actions = useThreadActions();

  const settings = useAppStore((state) => state.settings);
  const activeProjectId = useAppStore((state) => state.activeProjectId);
  const activeThreadId = useAppStore((state) => state.activeThreadId);
  const sidebarVisible = useAppStore((state) => state.sidebarVisible);
  const filterText = useAppStore((state) => state.filterText);
  const collapsedProjects = useAppStore((state) => state.collapsedProjects);
  const archivedExpanded = useAppStore((state) => state.archivedExpanded);
  const unreadThreads = useAppStore((state) => state.unreadThreads);
  const threads = useThreadStore((state) => state.threads);

  const [addingProject, setAddingProject] = useState(false);
  const [restoreChoice, setRestoreChoice] = useState<{
    path: string;
    candidates: ProjectRestoreCandidate[];
  } | null>(null);
  const [prompt, setPrompt] = useState<PromptState>(null);
  const [confirm, setConfirm] = useState<ConfirmState>(null);
  const [openingNotification, setOpeningNotification] = useState(false);
  const restoredRef = useRef(false);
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
  const activeProjectIndex = projects.findIndex((project) => project.id === activeProjectId);
  const restoringIndependent = activeProjectId == null && settings?.lastProjectId == null && !!settings?.lastThreadId;
  // A notification can select a project before projectsList has populated the sidebar.
  const outsideSidebar = useSessionsQuery(sessionScope(activeProjectId),
    activeProjectIndex < 0 && (!!activeThreadId || restoringIndependent));
  const activeSessions = activeProjectIndex >= 0
    ? sessionQueries[activeProjectIndex]?.data
    : outsideSidebar.data;
  const draftTarget = activeProjectId != null ? projectTarget(activeProjectId) : null;
  const draftQuery = useDraftQuery(draftTarget);
  const defaultsQuery = useCodexDefaultsQuery(activeThreadId == null ? draftTarget : null, activeProject?.folderRevision);

  useLayoutEffect(() => {
    actionsRef.current = actions;
  }, [actions]);

  const handleError = (error: unknown) => {
    useAppStore.getState().showToast(errorMessage(error, t), "error");
  };

  useEffect(() => {
    if (openingNotification || restoredRef.current || projectsQuery.isLoading || !settings) return;
    if (activeThreadId || (activeProjectId != null && projects.some((project) => project.id === activeProjectId))) {
      restoredRef.current = true;
      return;
    }
    if (restoringIndependent) {
      if (!outsideSidebar.data && !outsideSidebar.isError) return;
      const last = restorableSession(outsideSidebar.data, settings.lastThreadId);
      if (last) {
        restoredRef.current = true;
        restoredThreadRef.current = true;
        actionsRef.current.selectThread(null, last.threadId);
        return;
      }
    }
    if (projects.length === 0) {
      restoredRef.current = true;
      return;
    }
    const last = projects.find((project) => project.id === settings.lastProjectId);
    const selected = last ?? projects[0];
    useAppStore.getState().setActiveProjectId(selected.id);
    restoreRevisionRef.current = useAppStore.getState().navigationRevision;
    restoredRef.current = true;
  }, [activeProjectId, activeThreadId, outsideSidebar.data, outsideSidebar.isError, openingNotification, projects, projectsQuery.isLoading, restoringIndependent, settings]);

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
          cacheNotificationSession(queryClient, session);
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
    if (target) actionsRef.current.selectThread(activeProjectId, target.threadId);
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
    await ipc.projectsRemove(project.id);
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
    useAppStore.getState().showToast(t("sidebar.projectRemoved"), "success");
  };

  return (
    <div className="relative flex h-full min-h-0 overflow-hidden bg-canvas">
      {sidebarVisible ? (
        <Sidebar
          projects={projects}
          sessionsByProject={sessionsByProject}
          activeProjectId={activeProjectId}
          activeThreadId={activeThreadId}
          threadStates={threads}
          unreadThreads={unreadThreads}
          filterText={filterText}
          collapsedProjects={collapsedProjects}
          archivedExpanded={archivedExpanded}
          projectsLoading={projectsQuery.isLoading}
          addingProject={addingProject}
          onFilterTextChange={useAppStore.getState().setFilterText}
          onAddProject={() => void handleAddProject()}
          onSelectProject={actions.selectProject}
          onSelectThread={actions.selectThread}
          onNewThread={actions.newThread}
          onRenameProject={(project) => setPrompt({ kind: "project", project })}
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
          onUnarchiveThread={(_, session) =>
            void actions.unarchiveThread(session.session.threadId).catch(handleError)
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
          onToggleProjectCollapsed={useAppStore.getState().toggleProjectCollapsed}
          onToggleArchived={useAppStore.getState().toggleArchived}
          dark={dark}
          onToggleTheme={() => actions.persistSettings({ theme: dark ? "light" : "dark" })}
          onHideSidebar={() => {
            useAppStore.getState().setSidebarVisible(false);
            actions.persistSettings({ sidebarVisible: false });
          }}
          onOpenSettings={() => useAppStore.getState().setSettingsOpen(true)}
        />
      ) : null}

      <main className="relative min-w-0 flex-1">
        {!sidebarVisible && activeProjectId == null && !activeThreadId ? (
          <Button
            variant="secondary"
            size="sm"
            icon={PanelLeftOpen}
            className="absolute left-3 top-3 z-10"
            onClick={() => {
              useAppStore.getState().setSidebarVisible(true);
              actions.persistSettings({ sidebarVisible: true });
            }}
          >
            {t("thread.sidebarHidden")}
          </Button>
        ) : null}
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
          onRequestAddProject={() => void handleAddProject()}
          onRequestDeleteThread={(threadId, title) =>
            setConfirm({ kind: "deleteThread", threadId, title })
          }
          onRequestCleanupThread={(threadId, title) =>
            setConfirm({ kind: "cleanupThread", threadId, title })
          }
        />
      </main>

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
        formatError={(error) => errorMessage(error, t)}
        onCancel={() => setConfirm(null)}
        onConfirm={async () => {
          if (!confirm) return;
          if (confirm.kind === "removeProject") await handleRemoveProject(confirm.project);
          else await actions.deleteThread(confirm.threadId, confirm.kind === "cleanupThread");
        }}
        />
      ) : null}
    </div>
  );
}
