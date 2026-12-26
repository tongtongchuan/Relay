import { useCallback, useMemo } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import { useQueryClient } from "@tanstack/react-query";

import { flushTarget } from "./useComposerInput";
import { useI18n } from "../i18n";
import { independentTarget, sessionScope, sessionTarget } from "../lib/conversations";
import { errorMessage } from "../lib/errors";
import type {
  ConversationTarget,
  SessionScope,
  SidebarLayout,
  DraftInput,
  ItemPosition,
  PendingResponse,
  RelayIpc,
  SessionSummary,
  ThreadOptions,
  ThreadSnapshot,
  UpdateCheckResult,
} from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { cacheSession, queryKeys, useUpdateSettings } from "../lib/queries";
import { destinationFor, type Direction, type Destination } from "../stores/navigation";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { applySnapshot } from "../stores/threadSync";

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

  const updateLayout = useCallback((patch: Partial<SidebarLayout>) => {
    const app = useAppStore.getState();
    const sidebarLayout = { ...app.sidebarLayout, ...patch };
    app.setSidebarLayout(sidebarLayout);
    persistSettings({ sidebarLayout }, { onError: (error) => app.showToast(errorMessage(error, t), "error") });
  }, [persistSettings, t]);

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

  const navigate = useCallback((target: Destination, mode: Direction | "push" | "replace" = "push") => {
    const app = useAppStore.getState();
    app.navigate(target, mode);
    const projectId = "projectId" in target ? target.projectId : null;
    // Explicit visits (including shortcuts and notifications) reveal a hidden
    // destination. Startup restoration keeps the saved disclosures intact.
    let layout: SidebarLayout | undefined;
    if (mode !== "replace" && target.kind === "session") {
      const { sidebarLayout: current } = app;
      const rows = queryClient.getQueryData<SessionSummary[]>(queryKeys.sessions(sessionScope(projectId)));
      const pinned = rows?.find(({ session }) => session.threadId === target.threadId)?.session.pinOrder != null;
      const projectVisible = projectId !== null && !current.projectsCollapsed && !current.collapsedProjects.includes(projectId);
      if (pinned && current.pinnedCollapsed && !projectVisible) {
        layout = { ...current, pinnedCollapsed: false };
      } else if (!pinned && projectId === null && current.independentCollapsed) {
        layout = { ...current, independentCollapsed: false };
      } else if (!pinned && projectId !== null && !projectVisible) {
        layout = { ...current, projectsCollapsed: false, collapsedProjects: current.collapsedProjects.filter((id) => id !== projectId) };
      }
      if (layout) app.setSidebarLayout(layout);
    }
    persistSettings({
      ...(layout ? { sidebarLayout: layout } : {}),
      ...(projectId === null ? { clearLastProject: true } : { lastProjectId: projectId }),
      ...("threadId" in target ? { lastThreadId: target.threadId } : { clearLastThread: true }),
    });
  }, [persistSettings, queryClient]);

  const resolveVisit = useCallback((entry: Destination) => {
    if (!("threadId" in entry)) return { target: entry, unavailable: false };
    const list = queryClient.getQueryData<SessionSummary[]>(queryKeys.sessions(sessionScope(entry.projectId)));
    const session = list?.find((row) => row.session.threadId === entry.threadId)?.session;
    if (!session) {
      // A newly started thread can appear in the live store before the sidebar.
      return { target: entry, unavailable: !!list && !useThreadStore.getState().threads[entry.threadId] };
    }
    const target: Destination = { ...entry, kind: session.archivedAt == null ? "session" : "archived" };
    return { target, unavailable: session.missing };
  }, [queryClient]);

  const travel = useCallback((direction: Direction) => {
    const app = useAppStore.getState();
    if (direction === "back" && app.activeSubagent) {
      app.closeSubagent();
      return;
    }
    // A project removal or a missing rollout can invalidate older visits.
    for (const entry of [...app[direction]].reverse()) {
      const { target, unavailable } = resolveVisit(entry);
      if (unavailable) {
        app.forget((candidate) => candidate === entry);
        continue;
      }
      navigate(target, direction);
      return;
    }
  }, [navigate, resolveVisit]);

  const newThread = useCallback((projectId: number | null) => {
    navigate(destinationFor(projectId, null));
  }, [navigate]);

  const selectProject = useCallback((projectId: number) => newThread(projectId), [newThread]);

  const selectThread = useCallback(
    (projectId: number | null, threadId: string, jump?: ItemPosition | "bottom", replace = false) => {
      const { target } = resolveVisit({ kind: "session", projectId, threadId, jump });
      navigate(target, replace ? "replace" : "push");
    },
    [navigate, resolveVisit],
  );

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
      applySnapshot(ipc, queryClient, snapshot);
      return snapshot;
    },
    [ipc, queryClient],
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
      revision: number,
      navigationRevision = useAppStore.getState().navigationRevision,
    ) => publishNewThread(await ipc.threadStart(target, input, revision), navigationRevision),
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

  const removeFromNavigation = useCallback((threadId: string) => {
    useThreadStore.getState().removeThread(threadId);
    const app = useAppStore.getState();
    if (app.activeThreadId === threadId) {
      navigate(destinationFor(app.activeProjectId, null), "replace");
    }
    app.forget((target) => "threadId" in target && target.threadId === threadId);
    invalidateSessions(threadId);
  }, [invalidateSessions, navigate]);

  const archiveThread = useCallback(
    async (threadId: string, quiet = false) => {
      await flushTarget(ipc, sessionTarget(threadId));
      const session = await ipc.threadArchive(threadId);
      cacheSession(queryClient, session);
      removeFromNavigation(threadId);
      if (!quiet) useAppStore.getState().showToast(session.codexArchivePending
        ? t("sidebar.pendingSync") : t("sidebar.threadArchived"), session.codexArchivePending ? "info" : "success");
      return session.codexArchivePending;
    },
    [ipc, queryClient, removeFromNavigation, t],
  );

  const unarchiveThread = useCallback(
    async (threadId: string, quiet = false) => {
      const session = await ipc.threadUnarchive(threadId);
      cacheSession(queryClient, session);
      const app = useAppStore.getState();
      if (app.activeThreadId === threadId) {
        const { projectId } = session;
        if (projectId !== null) {
          updateLayout({ projectsCollapsed: false, collapsedProjects: app.sidebarLayout.collapsedProjects.filter((id) => id !== projectId) });
        } else updateLayout({ independentCollapsed: false });
        app.navigate({ kind: "session", projectId, threadId }, "replace");
      }
      invalidateSessions(threadId);
      if (!quiet) app.showToast(session.codexArchivePending
        ? t("sidebar.pendingSync") : t("sidebar.threadUnarchived"), session.codexArchivePending ? "info" : "success");
      return session.codexArchivePending;
    },
    [invalidateSessions, ipc, queryClient, t, updateLayout],
  );

  const deleteThread = useCallback(
    async (threadId: string, cleanupOnly = false, trashPath?: string, quiet = false) => {
      if (!cleanupOnly) await flushTarget(ipc, sessionTarget(threadId));
      const retainedPath = cleanupOnly
        ? await ipc.threadCleanupMissing(threadId).then(() => null)
        : await ipc.threadDelete(threadId, trashPath);
      removeFromNavigation(threadId);
      void queryClient.invalidateQueries({ queryKey: queryKeys.draft(independentTarget) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.heldDrafts(independentTarget) });
      const app = useAppStore.getState();
      if (retainedPath) app.showToast(t("directory.trashFailed", { path: retainedPath }), "error", 8000);
      else if (!quiet) app.showToast(t("sidebar.threadDeleted"), "success");
    },
    [ipc, queryClient, removeFromNavigation, t],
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
        void queryClient.invalidateQueries({ queryKey: queryKeys.draftTargets });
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
      updateLayout,
      navigate,
      travel,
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
      updateLayout,
      renameThread,
      respondPending,
      resyncThread,
      navigate,
      travel,
      selectProject,
      selectThread,
      setGoal,
      setOptions,
      startThread,
      unarchiveThread,
    ],
  );
}
