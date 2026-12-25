import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { sessionScope } from "../lib/conversations";
import type { useThreadActions } from "./useThreadActions";
import type { Project, SessionSummary } from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus, useThreadStore } from "../stores/threadStore";

export function useShortcuts(actions: ReturnType<typeof useThreadActions>, enabled: boolean) {
  const queryClient = useQueryClient();

  useEffect(() => {
    if (!enabled) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.metaKey && !event.ctrlKey) return;
      const app = useAppStore.getState();
      if (app.settingsOpen || app.quitPromptOpen) return;

      const key = event.key.toLowerCase();
      if (key === "n") {
        event.preventDefault();
        const projectId =
          app.activeProjectId ??
          queryClient.getQueryData<Array<{ id: number }>>(queryKeys.projects)?.[0]?.id;
        if (projectId != null) actions.newThread(projectId);
        return;
      }
      if (key === "b") {
        event.preventDefault();
        const next = !app.sidebarVisible;
        app.setSidebarVisible(next);
        actions.persistSettings({ sidebarVisible: next });
        return;
      }
      if (event.key === ",") {
        event.preventDefault();
        app.setSettingsOpen(true);
        return;
      }
      if (event.key === ".") {
        event.preventDefault();
        const threadId = app.activeThreadId;
        if (!threadId) return;
        const replica = useThreadStore.getState().threads[threadId];
        if (replica && isActiveTurnStatus(replica.snapshot.status)) {
          void actions.interrupt(threadId).catch(() => undefined);
        }
        return;
      }
      if (/^[1-9]$/.test(event.key)) {
        event.preventDefault();
        const index = Number(event.key) - 1;
        const projects =
          queryClient.getQueryData<Project[]>(queryKeys.projects) ?? [];
        const recent = projects
          .flatMap((project) =>
            (
              queryClient.getQueryData<SessionSummary[]>(queryKeys.sessions(sessionScope(project.id))) ?? []
            ).map((summary) => ({ projectId: project.id, summary })),
          )
          .filter(
            ({ summary }) =>
              summary.session.archivedAt == null && !summary.session.missing,
          )
          .sort(
            (a, b) =>
              (b.summary.updatedAt ?? b.summary.session.createdAt) -
              (a.summary.updatedAt ?? a.summary.session.createdAt),
          );
        const target = recent[index];
        if (target) actions.selectThread(target.projectId, target.summary.session.threadId);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [actions, enabled, queryClient]);
}
