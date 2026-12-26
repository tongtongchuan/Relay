import { useEffect, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { sessionScope } from "../lib/conversations";
import type { useThreadActions } from "./useThreadActions";
import type { Project, SessionSummary } from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus, useThreadStore } from "../stores/threadStore";

export function useShortcuts(actions: ReturnType<typeof useThreadActions>, enabled: boolean) {
  const queryClient = useQueryClient();
  const composing = useRef<EventTarget | null>(null);

  useEffect(() => {
    if (!enabled) return;
    const onCompositionStart = (event: CompositionEvent) => { composing.current = event.target; };
    const onCompositionEnd = () => { composing.current = null; };
    const blocked = () => {
      if (composing.current instanceof Element && composing.current.isConnected) return true;
      const app = useAppStore.getState();
      return app.settingsOpen || app.quitPromptOpen || !!document.querySelector('[role="dialog"], [role="menu"]');
    };
    const onSideButton = (event: MouseEvent) => {
      if (event.button !== 3 && event.button !== 4) return;
      event.preventDefault();
      if (event.type === "mousedown" && !blocked()) actions.travel(event.button === 3 ? "back" : "forward");
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || blocked() || event.isComposing || event.keyCode === 229) return;
      if (event.altKey && !event.metaKey && !event.ctrlKey && !event.shiftKey &&
          (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
        event.preventDefault();
        actions.travel(event.key === "ArrowLeft" ? "back" : "forward");
        return;
      }
      if (!event.metaKey && !event.ctrlKey) return;
      const app = useAppStore.getState();

      const key = event.key.toLowerCase();
      if (key === "n") {
        event.preventDefault();
        actions.newThread(null);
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
        const recent = [...projects.map(({ id }) => id), null]
          .flatMap((projectId) =>
            (
              queryClient.getQueryData<SessionSummary[]>(queryKeys.sessions(sessionScope(projectId))) ?? []
            ).map((summary) => ({ projectId, summary })),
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
    window.addEventListener("compositionstart", onCompositionStart, true);
    window.addEventListener("compositionend", onCompositionEnd, true);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("mousedown", onSideButton);
    window.addEventListener("auxclick", onSideButton);
    return () => {
      window.removeEventListener("compositionstart", onCompositionStart, true);
      window.removeEventListener("compositionend", onCompositionEnd, true);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("mousedown", onSideButton);
      window.removeEventListener("auxclick", onSideButton);
    };
  }, [actions, enabled, queryClient]);
}
