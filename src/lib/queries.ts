import { skipToken, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { useAppStore } from "../stores/appStore";
import { useIpc } from "./ipc/context";
import type { AppSettings, SettingsUpdate, ConversationTarget, SessionScope } from "./ipc";

export const queryKeys = {
  appInfo: ["app-info"] as const,
  codexProbe: ["codex-probe"] as const,
  codexDefaults: ["codex-defaults"] as const,
  settings: ["settings"] as const,
  projects: ["projects"] as const,
  sessions: (scope: SessionScope) => ["sessions", scope] as const,
  archivedHistory: (threadId: string, archivedAt: number) => ["archived-history", threadId, archivedAt] as const,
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

export function useProjectsQuery(enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.projects,
    queryFn: () => ipc.projectsList(),
    enabled,
  });
}

export function useSessionsQuery(scope: SessionScope, enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.sessions(scope),
    queryFn: () => ipc.sessionsList(scope, true),
    enabled,
  });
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

export function useUpdateSettings() {
  const ipc = useIpc();
  const queryClient = useQueryClient();
  return useMutation<AppSettings, unknown, SettingsUpdate>({
    // Navigation and settings dialogs share a single persisted settings record.
    scope: { id: "settings" },
    mutationFn: (update) => ipc.settingsUpdate(update),
    onSuccess: (settings) => {
      queryClient.setQueryData(queryKeys.settings, settings);
      useAppStore.getState().setSettings(settings);
    },
  });
}
