import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { useAppStore } from "../stores/appStore";
import { useIpc } from "./ipc/context";
import type { AppSettings, SettingsUpdate } from "./ipc";

export const queryKeys = {
  appInfo: ["app-info"] as const,
  codexProbe: ["codex-probe"] as const,
  codexDefaults: ["codex-defaults"] as const,
  settings: ["settings"] as const,
  projects: ["projects"] as const,
  sessions: (projectId: number | null) => ["sessions", projectId] as const,
  archivedHistory: (threadId: string, archivedAt: number) => ["archived-history", threadId, archivedAt] as const,
  draft: (projectId: number | null) => ["draft", projectId] as const,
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

export function useSessionsQuery(projectId: number | null, enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.sessions(projectId),
    queryFn: () => ipc.sessionsList(projectId as number, true),
    enabled: enabled && projectId != null,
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

export function useDraftQuery(projectId: number | null, enabled = true) {
  const ipc = useIpc();
  return useQuery({
    queryKey: queryKeys.draft(projectId),
    queryFn: () => ipc.draftsGet(projectId as number),
    enabled: enabled && projectId != null,
  });
}

export function useCodexDefaultsQuery(projectId: number | null) {
  const ipc = useIpc();
  const executable = useAppStore((state) => state.settings?.codexPath);
  return useQuery({
    queryKey: [...queryKeys.codexDefaults, projectId, executable],
    queryFn: () => ipc.codexDefaults(projectId as number),
    enabled: projectId != null,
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
