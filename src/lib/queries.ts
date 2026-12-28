import { type QueryClient, skipToken, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";

import { useAppStore } from "../stores/appStore";
import { projectTarget, sessionScope } from "./conversations";
import { useIpc } from "./ipc/context";
import type { AppSettings, SettingsUpdate, ConversationTarget, Project, Session, SessionScope, SessionSummary } from "./ipc";

export const queryKeys = {
  appInfo: ["app-info"] as const,
  codexProbe: ["codex-probe"] as const,
  codexDefaults: ["codex-defaults"] as const,
  settings: ["settings"] as const,
  projects: ["projects"] as const,
  sessions: (scope: SessionScope) => ["sessions", scope] as const,
  threadMatches: (threadId: string | undefined) => ["search", "thread", threadId] as const,
  archivedHistory: (threadId: string, archivedAt: number) => ["archived-history", threadId, archivedAt] as const,
  locations: ["location"] as const,
  location: (target: ConversationTarget | null) => [...queryKeys.locations, target] as const,
  heldDrafts: (target: ConversationTarget) => ["held-drafts", target] as const,
  draftTargets: ["draft-targets"] as const,
  draft: (target: ConversationTarget | null) => ["draft", target] as const,
  models: ["models"] as const,
  collaborationModes: ["collaboration-modes"] as const,
};

export function useAppInfoQuery() {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.appInfo,
    queryFn: () => ipc.appInfo(),
    staleTime: Infinity,
  });
}

export function useCodexProbeQuery() {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.codexProbe,
    queryFn: () => ipc.codexProbe(),
    retry: false,
  });
}

export function useSettingsQuery() {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.settings,
    queryFn: () => ipc.settingsGet(),
    staleTime: Infinity,
  });
}

// A separate, unobserved query would expire while the project list can still
// show an old revision after a failed refresh. Keep only IDs and revisions.
const rejectedRevisions = new WeakMap<QueryClient, Map<number, number>>();

export function rejectProjectRevision(client: QueryClient, id: number, revision: number) {
  const rejected = rejectedRevisions.get(client) ?? new Map<number, number>();
  rejected.set(id, revision);
  rejectedRevisions.set(client, rejected);
}

export function isProjectRevisionRejected(client: QueryClient, project: Project) {
  return rejectedRevisions.get(client)?.get(project.id) === project.folderRevision;
}

export function useProjectsQuery(enabled = true) {
  const ipc = useIpc();
  const client = useQueryClient();
  const query = useQuery({
    queryKey: queryKeys.projects,
    queryFn: () => ipc.projectsList(),
    enabled,
  });
  useEffect(() => {
    const rejected = rejectedRevisions.get(client);
    if (!rejected || !query.data) return;
    for (const [id, revision] of rejected) {
      const current = query.data.find((project) => project.id === id);
      if (!current || current.folderRevision > revision) rejected.delete(id);
    }
    if (!rejected.size) rejectedRevisions.delete(client);
  }, [client, query.data]);
  return query;
}

export function useProjectLocationQuery(project: Project | null) {
  const ipc = useIpc();
  const target = project ? projectTarget(project.id) : null;
  const query = useQuery({
    queryKey: [...queryKeys.location(target), project?.folderRevision],
    queryFn: target ? () => ipc.resolveTarget(target) : skipToken,
    staleTime: 0,
    refetchOnWindowFocus: true,
    retry: false,
  });
  // React Query observes visibilitychange. Switching between visible desktop
  // windows can change folder availability without hiding the webview.
  const { refetch } = query;
  const enabled = project !== null;
  useEffect(() => {
    if (!enabled) return;
    const refresh = () => { void refetch({ cancelRefetch: false }); };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [enabled, refetch]);
  return query;
}

export function invalidateLocations(client: QueryClient) {
  return Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.locations }),
    client.invalidateQueries({ queryKey: queryKeys.codexDefaults }),
  ]);
}

export function invalidateProjects(client: QueryClient) {
  return Promise.all([
    client.invalidateQueries({ queryKey: queryKeys.projects }),
    invalidateLocations(client),
  ]);
}

export function useSessionsQuery(scope: SessionScope, enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.sessions(scope),
    queryFn: () => ipc.sessionsList(scope, true),
    enabled,
  });
}

// Seed routing before navigation can mount ThreadAutoOpen. Keep loaded metadata,
// but replace a list request that may have captured an older archive state.
export function cacheSession(client: QueryClient, session: Session) {
  const queryKey = queryKeys.sessions(sessionScope(session.projectId));
  const state = client.getQueryState<SessionSummary[]>(queryKey);
  const summaries = state?.data ?? [];
  const index = summaries.findIndex((item) => item.session.threadId === session.threadId);
  const next = summaries.slice();
  if (index >= 0) {
    next[index] = { ...summaries[index], session };
  } else {
    next.push({ session, title: "", preview: "", updatedAt: null, codexStatus: null });
  }
  client.setQueryData(queryKey, next);
  if (index < 0 || state?.fetchStatus === "fetching") {
    void client.invalidateQueries({ queryKey }, { cancelRefetch: true });
  }
}

// A historical read must never populate the live store or overwrite a restored thread.
export function useArchivedHistoryQuery(threadId: string, archivedAt: number) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.archivedHistory(threadId, archivedAt),
    queryFn: () => ipc.threadReadArchived(threadId),
    staleTime: Infinity,
    gcTime: 60_000,
    retry: false,
  });
}

export function useDraftQuery(target: ConversationTarget | null) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.draft(target),
    queryFn: target ? () => ipc.draftsGet(target) : skipToken,
    networkMode: "always",
  });
}

export function useCodexDefaultsQuery(target: ConversationTarget | null, folderRevision?: number) {
  const ipc = useIpc();
  const executable = useAppStore((state) => state.settings?.codexPath);
  return useQuery({
    queryKey: [...queryKeys.codexDefaults, target, folderRevision, executable],
    queryFn: target ? () => ipc.codexDefaults(target) : skipToken,
    retry: false,
    staleTime: 0,
    refetchOnWindowFocus: true,
  });
}

export function useModelsQuery(enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.models,
    queryFn: () => ipc.modelsList(),
    enabled,
    staleTime: 60_000,
  });
}

export function useCollaborationModesQuery(enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.collaborationModes,
    queryFn: () => ipc.collaborationModesList(),
    enabled,
    staleTime: 60_000,
  });
}

// A fast switch followed by Quit can leave a later navigation mutation
// paused behind an earlier one in the same React Query scope.
export function waitForSettings(client: QueryClient) {
  const pending = () => client.isMutating({ mutationKey: queryKeys.settings }) > 0;
  if (!pending()) return;
  return new Promise<void>((resolve) => {
    const unsubscribe = client.getMutationCache().subscribe(() => {
      if (pending()) return;
      unsubscribe();
      resolve();
    });
  });
}

export function useUpdateSettings() {
  const ipc = useIpc();
  const queryClient = useQueryClient();
  return useMutation<AppSettings, unknown, SettingsUpdate>({
    // Navigation and settings dialogs share a single persisted settings record.
    scope: { id: "settings" },
    mutationKey: queryKeys.settings,
    networkMode: "always",
    mutationFn: (update) => ipc.settingsUpdate(update),
    onSuccess: (settings) => {
      queryClient.setQueryData(queryKeys.settings, settings);
      useAppStore.getState().setSettings(settings);
    },
  });
}
