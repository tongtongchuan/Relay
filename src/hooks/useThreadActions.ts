import { useCallback, useMemo } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import { useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { independentTarget, sessionScope } from "../lib/conversations";
import { errorMessage } from "../lib/errors";
import type {
  ConversationTarget,
  SessionScope,
  DraftInput,
  PendingResponse,
  RelayIpc,
  SessionSummary,
  ThreadOptions,
  ThreadSnapshot,
  UpdateCheckResult,
} from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { queryKeys, useUpdateSettings } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";

// An editor can remount during Plan validation. Order edits by thread across
// mounts and merge each patch only when the previous reply has been applied.
type OptionWrites = Map<string, Promise<void>>;
const optionWrites = new WeakMap<RelayIpc, StoreApi<OptionWrites>>();

function writesFor(ipc: RelayIpc) {
  let writes = optionWrites.get(ipc);
  if (!writes) {
    writes = createStore<OptionWrites>(() => new Map());
    optionWrites.set(ipc, writes);
  }
  return writes;
}

export function useOptionsPending(ipc: RelayIpc, threadId?: string) {
  return useStore(writesFor(ipc), (writes) => !!threadId && writes.has(threadId));
}

async function editOptions(ipc: RelayIpc, snapshot: ThreadSnapshot, patch: Partial<ThreadOptions>) {
  const { threadId } = snapshot;
  const writes = writesFor(ipc);
  const commit = async () => {
    const store = useThreadStore.getState();
    const current = store.threads[threadId]?.snapshot ?? snapshot;
    const saved = await ipc.threadSetOptions(threadId, { ...current.options, ...patch });
    store.confirmOptions(threadId, saved);
  };
  const previous = writes.getState().get(threadId);
  const next = previous ? previous.then(commit, commit) : commit();
  writes.setState((current) => new Map(current).set(threadId, next), true);
  try {
    await next;
  } finally {
    if (writes.getState().get(threadId) === next) {
      const remaining = new Map(writes.getState());
      remaining.delete(threadId);
      writes.setState(remaining, true);
    }
  }
}

export function useThreadActions() {
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const { t } = useI18n();

  const { mutate: persistSettings } = useUpdateSettings();

  const invalidateSessions = useCallback((target: SessionScope | string) => {
    if (typeof target !== "string") {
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
    (projectId: number | null, threadId: string) => {
      useAppStore.getState().setActiveThreadId(threadId, projectId);
      persistSettings(projectId === null
        ? { clearLastProject: true, lastThreadId: threadId }
        : { lastProjectId: projectId, lastThreadId: threadId });
    },
    [persistSettings],
  );

  const newThread = useCallback((projectId: number | null) => {
    if (projectId !== null) return selectProject(projectId);
    useAppStore.getState().setActiveProjectId(null);
    persistSettings({ clearLastProject: true, clearLastThread: true });
  }, [persistSettings, selectProject]);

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

  const publishNewThread = useCallback(
    (snapshot: ThreadSnapshot, navigationRevision: number) => {
      useThreadStore.getState().upsertSnapshot(snapshot);
      if (useAppStore.getState().navigationRevision === navigationRevision) {
        selectThread(snapshot.projectId, snapshot.threadId);
      }
      invalidateSessions(sessionScope(snapshot.projectId));
      return snapshot;
    },
    [invalidateSessions, selectThread],
  );

  const startThread = useCallback(
    async (
      target: ConversationTarget,
      input: DraftInput,
      navigationRevision = useAppStore.getState().navigationRevision,
    ) => publishNewThread(await ipc.threadStart(target, input), navigationRevision),
    [ipc, publishNewThread],
  );

  const interrupt = useCallback(
    async (threadId: string) => {
      await ipc.threadInterrupt(threadId);
      useAppStore.getState().showToast(t("thread.interruptSent"), "info");
    },
    [ipc, t],
  );

  const setOptions = useCallback(
    (snapshot: ThreadSnapshot, patch: Partial<ThreadOptions>) => editOptions(ipc, snapshot, patch),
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
    async (threadId: string) => {
      const { navigationRevision } = useAppStore.getState();
      const snapshot = publishNewThread(await ipc.threadFork(threadId), navigationRevision);
      const shared = snapshot.directoryId != null;
      useAppStore.getState().showToast(
        t(shared ? "directory.forkShared" : "sidebar.threadForked"), "success", shared ? 6500 : undefined,
      );
      return snapshot;
    },
    [ipc, publishNewThread, t],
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
    async (threadId: string, cleanupOnly = false, trashPath?: string) => {
      const retainedPath = cleanupOnly
        ? await ipc.threadCleanupMissing(threadId).then(() => null)
        : await ipc.threadDelete(threadId, trashPath);
      useThreadStore.getState().removeThread(threadId);
      const app = useAppStore.getState();
      if (app.activeThreadId === threadId) {
        app.setActiveThreadId(null);
        persistSettings({ clearLastThread: true });
      }
      invalidateSessions(threadId);
      void queryClient.invalidateQueries({ queryKey: queryKeys.draft(independentTarget) });
      if (retainedPath) app.showToast(t("directory.trashFailed", { path: retainedPath }), "error", 8000);
      else app.showToast(t("sidebar.threadDeleted"), "success");
    },
    [invalidateSessions, ipc, persistSettings, queryClient, t],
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

  const addProject = useCallback(
    async (path: string, restoreProjectId: number | null) => {
      const result = await ipc.projectsAdd(path, restoreProjectId);
      if (result.kind === "added") {
        await queryClient.invalidateQueries({ queryKey: queryKeys.projects });
        selectProject(result.project.id);
        useAppStore.getState().showToast(t("sidebar.projectAdded"), "success");
      }
      return result;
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
      interrupt,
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
      addProject,
      clearCodexProbeCache,
      checkUpdates,
    }),
    [
      addProject,
      archiveThread,
      checkUpdates,
      clearCodexProbeCache,
      clearGoal,
      deleteThread,
      forkThread,
      interrupt,
      ipc,
      newThread,
      openSubagent,
      openThread,
      persistSettings,
      renameThread,
      respondPending,
      resyncThread,
      selectProject,
      selectThread,
      setGoal,
      setOptions,
      startThread,
      unarchiveThread,
    ],
  );
}
