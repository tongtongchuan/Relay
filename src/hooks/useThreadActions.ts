import { useCallback, useMemo } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type {
  Attachment,
  PendingResponse,
  SendOutcome,
  SessionSummary,
  ThreadOptions,
  ThreadSnapshot,
  UpdateCheckResult,
} from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { queryKeys, useUpdateSettings } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";

export function useThreadActions() {
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const { t } = useI18n();

  const { mutate: persistSettings } = useUpdateSettings();

  const invalidateSessions = useCallback((target: number | string) => {
    if (typeof target === "number") {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sessions(target) }, { cancelRefetch: false });
      return;
    }
    void queryClient.invalidateQueries({
      queryKey: ["sessions"],
      predicate: (query) => queryClient.getQueryData<SessionSummary[]>(query.queryKey)
        ?.some(({ session }) => session.threadId === target) ?? false,
    }, { cancelRefetch: false });
  }, [queryClient]);

  const selectProject = useCallback(
    (projectId: number) => {
      useAppStore.getState().selectProject(projectId);
      persistSettings({ lastProjectId: projectId, clearLastThread: true });
    },
    [persistSettings],
  );

  const selectThread = useCallback(
    (projectId: number, threadId: string) => {
      useAppStore.getState().setActiveThreadId(threadId, projectId);
      persistSettings({ lastProjectId: projectId, lastThreadId: threadId });
    },
    [persistSettings],
  );

  const newThread = selectProject;

  const openThread = useCallback(
    async (threadId: string): Promise<ThreadSnapshot> => {
      const snapshot = await ipc.threadOpen(threadId);
      useThreadStore.getState().upsertSnapshot(snapshot);
      return snapshot;
    },
    [ipc],
  );

  const resyncThread = useCallback(
    async (threadId: string): Promise<ThreadSnapshot> => {
      const snapshot = await ipc.threadResync(threadId);
      useThreadStore.getState().upsertSnapshot(snapshot);
      return snapshot;
    },
    [ipc],
  );

  const startThread = useCallback(
    async (projectId: number, text: string, attachments: Attachment[]) => {
      const { navigationRevision } = useAppStore.getState();
      const snapshot = await ipc.threadStart(projectId, text, attachments);
      useThreadStore.getState().upsertSnapshot(snapshot);
      if (useAppStore.getState().navigationRevision === navigationRevision) {
        selectThread(projectId, snapshot.threadId);
      }
      invalidateSessions(projectId);
      void queryClient.invalidateQueries({ queryKey: queryKeys.draft(projectId) });
      return snapshot;
    },
    [invalidateSessions, ipc, selectThread, queryClient],
  );

  const send = useCallback(
    (threadId: string, text: string, attachments: Attachment[]): Promise<SendOutcome> =>
      ipc.threadSend(threadId, text, attachments),
    [ipc],
  );

  const steer = useCallback(
    (threadId: string, text: string, attachments: Attachment[], expectedTurnId: string) =>
      ipc.threadSteer(threadId, text, attachments, expectedTurnId),
    [ipc],
  );

  const queueAdd = useCallback(
    async (threadId: string, text: string, attachments: Attachment[], expectedTurnId: string) => {
      await ipc.threadQueueAdd(threadId, text, attachments, expectedTurnId);
    },
    [ipc],
  );

  const queueRemove = useCallback(
    (threadId: string, itemId: number) => ipc.threadQueueRemove(threadId, itemId),
    [ipc],
  );

  const interrupt = useCallback(
    async (threadId: string) => {
      await ipc.threadInterrupt(threadId);
      useAppStore.getState().showToast(t("thread.interruptSent"), "info");
    },
    [ipc, t],
  );

  const compact = useCallback(
    (threadId: string) => ipc.threadCompact(threadId),
    [ipc],
  );

  // Only sequenced events and snapshots may change the replica. Command
  // replies can arrive after newer changes to the same field.
  const setOptions = useCallback(
    async (threadId: string, options: ThreadOptions) => {
      await ipc.threadSetOptions(threadId, options);
    },
    [ipc],
  );

  const setGoal = useCallback(
    async (threadId: string, objective: string) => {
      await ipc.threadSetGoal(threadId, objective);
    },
    [ipc],
  );

  const clearGoal = useCallback(
    async (threadId: string) => {
      await ipc.threadClearGoal(threadId);
    },
    [ipc],
  );

  const renameThread = useCallback(
    async (threadId: string, name: string) => {
      await ipc.threadRename(threadId, name);
      invalidateSessions(threadId);
      useAppStore.getState().showToast(t("sidebar.threadRenamed"), "success");
    },
    [invalidateSessions, ipc, t],
  );

  const forkThread = useCallback(
    async (threadId: string, projectId?: number) => {
      const { navigationRevision } = useAppStore.getState();
      const snapshot = await ipc.threadFork(threadId);
      useThreadStore.getState().upsertSnapshot(snapshot);
      const app = useAppStore.getState();
      const resolvedProjectId = projectId ?? snapshot.projectId ?? app.activeProjectId;
      if (resolvedProjectId != null && app.navigationRevision === navigationRevision) {
        selectThread(resolvedProjectId, snapshot.threadId);
      }
      invalidateSessions(resolvedProjectId ?? threadId);
      app.showToast(t("sidebar.threadForked"), "success");
      return snapshot;
    },
    [invalidateSessions, ipc, selectThread, t],
  );

  const archiveThread = useCallback(
    async (threadId: string) => {
      await ipc.threadArchive(threadId);
      useThreadStore.getState().removeThread(threadId);
      const app = useAppStore.getState();
      if (app.activeThreadId === threadId) {
        app.setActiveThreadId(null);
        persistSettings({ clearLastThread: true });
      }
      invalidateSessions(threadId);
      app.showToast(t("sidebar.threadArchived"), "success");
    },
    [invalidateSessions, ipc, persistSettings, t],
  );

  const unarchiveThread = useCallback(
    async (threadId: string) => {
      await ipc.threadUnarchive(threadId);
      const app = useAppStore.getState();
      const projectId = app.activeProjectId;
      if (app.activeThreadId === threadId && projectId != null && app.collapsedProjects[projectId]) {
        app.toggleProjectCollapsed(projectId);
      }
      invalidateSessions(threadId);
      app.showToast(t("sidebar.threadUnarchived"), "success");
    },
    [invalidateSessions, ipc, t],
  );

  const deleteThread = useCallback(
    async (threadId: string, cleanupOnly = false) => {
      if (cleanupOnly) await ipc.threadCleanupMissing(threadId);
      else await ipc.threadDelete(threadId);
      useThreadStore.getState().removeThread(threadId);
      const app = useAppStore.getState();
      if (app.activeThreadId === threadId) {
        app.setActiveThreadId(null);
        persistSettings({ clearLastThread: true });
      }
      invalidateSessions(threadId);
      app.showToast(t("sidebar.threadDeleted"), "success");
    },
    [invalidateSessions, ipc, persistSettings, t],
  );

  const openSubagent = useCallback(
    async (parentThreadId: string, childThreadId: string) => {
      const { navigationRevision } = useAppStore.getState();
      const snapshot = await ipc.subagentOpen(parentThreadId, childThreadId);
      useThreadStore.getState().upsertSnapshot(snapshot);
      const app = useAppStore.getState();
      if (app.navigationRevision === navigationRevision) {
        app.openSubagent(parentThreadId, childThreadId);
      }
      return snapshot;
    },
    [ipc],
  );

  const respondPending = useCallback(
    (threadId: string, requestId: string, response: PendingResponse) =>
      ipc.pendingRespond(threadId, requestId, response),
    [ipc],
  );

  const saveDraft = useCallback(
    async (projectId: number, text: string, attachments: Attachment[]) => {
      const draft = await ipc.draftsSave(projectId, text, attachments);
      queryClient.setQueryData(queryKeys.draft(projectId), draft);
    },
    [ipc, queryClient],
  );

  const clearDraft = useCallback(
    async (projectId: number) => {
      await ipc.draftsClear(projectId);
      queryClient.setQueryData(queryKeys.draft(projectId), null);
    },
    [ipc, queryClient],
  );

  const addProject = useCallback(
    async (path: string) => {
      const project = await ipc.projectsAdd(path);
      await queryClient.invalidateQueries({ queryKey: queryKeys.projects });
      selectProject(project.id);
      useAppStore.getState().showToast(t("sidebar.projectAdded"), "success");
      return project;
    },
    [ipc, queryClient, selectProject, t],
  );

  const clearCodexProbeCache = useCallback(async () => {
    const probe = await ipc.codexProbe();
    useAppStore.getState().setCodexProbe(probe);
    queryClient.setQueryData(queryKeys.codexProbe, probe);
    return probe;
  }, [ipc, queryClient]);

  const checkUpdates = useCallback(async (): Promise<UpdateCheckResult> => {
    try {
      return await ipc.updaterCheck();
    } catch (error) {
      throw new Error(errorMessage(error, t));
    }
  }, [ipc, t]);

  return useMemo(
    () => ({
      ipc,
      persistSettings,
      selectProject,
      selectThread,
      newThread,
      openThread,
      resyncThread,
      startThread,
      send,
      steer,
      queueAdd,
      queueRemove,
      interrupt,
      compact,
      setOptions,
      setGoal,
      clearGoal,
      renameThread,
      forkThread,
      archiveThread,
      unarchiveThread,
      deleteThread,
      openSubagent,
      respondPending,
      saveDraft,
      clearDraft,
      addProject,
      clearCodexProbeCache,
      checkUpdates,
    }),
    [
      addProject,
      archiveThread,
      checkUpdates,
      clearCodexProbeCache,
      clearDraft,
      clearGoal,
      compact,
      deleteThread,
      forkThread,
      interrupt,
      ipc,
      newThread,
      openSubagent,
      openThread,
      persistSettings,
      queueAdd,
      queueRemove,
      renameThread,
      respondPending,
      resyncThread,
      saveDraft,
      selectProject,
      selectThread,
      send,
      setGoal,
      setOptions,
      startThread,
      steer,
      unarchiveThread,
    ],
  );
}
