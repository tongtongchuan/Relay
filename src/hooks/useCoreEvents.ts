import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { resolveLanguage, translate } from "../i18n";
import { errorMessage } from "../lib/errors";
import { flushWorkspace } from "./useComposerInput";
import { invalidateProjects, queryKeys } from "../lib/queries";
import type { AppNotification, CoreEvent, ReadingState, RelayIpc, SessionScope } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { markCompleted, savedReading } from "../stores/reading";
import { createThreadSync } from "../stores/threadSync";
import { useIpc } from "../lib/ipc/context";

export function handleNotification(
  notification: AppNotification, ipc: RelayIpc, saved?: ReadingState | null,
) {
  // Approval and question badges belong to pendingRequests. The mounted
  // timeline acknowledges completions only after the reply is actually seen.
  if (notification.kind !== "turnCompleted" && notification.kind !== "turnFailed") return;
  markCompleted(notification.threadId, ipc, saved);
}

export function useCoreEvents() {
  const ipc = useIpc();
  const queryClient = useQueryClient();

  useEffect(() => {
    let active = true;
    let unlisteners: Array<() => void> = [];

    const invalidateSessions = (scope: SessionScope) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.sessions(scope) });
    };

    const threads = createThreadSync(ipc, queryClient, invalidateSessions);

    // Batch a burst of edits without waiting for a continuous stream to stop.
    // Let an in-flight read finish before requesting the next cut.
    let findTimer: ReturnType<typeof setTimeout> | undefined;
    let scheduledThread: string | undefined;
    const refreshFind = (threadId: string) => {
      if (findTimer && scheduledThread === threadId) return;
      clearTimeout(findTimer);
      scheduledThread = threadId;
      findTimer = setTimeout(() => {
        findTimer = undefined;
        const { activeThreadId, findRequest } = useAppStore.getState();
        if (!findRequest || activeThreadId !== threadId) return;
        const filters = { queryKey: queryKeys.threadMatches(threadId) };
        if (queryClient.isFetching(filters)) refreshFind(threadId);
        else void queryClient.invalidateQueries(filters);
      }, 200);
    };

    const handleCoreEvent = (event: CoreEvent) => {
      if (!active) return;
      const { searchOpen, findRequest, activeThreadId } = useAppStore.getState();
      // A reference picker can be searching without the global dialog.
      // Source buttons also need to reflect a removed session or project.
      const catalogChange = event.type === "sessionsChanged" ||
        (event.type === "catalogChanged" && event.catalog === "projects") ||
        (event.type === "thread" && (event.event.type === "snapshot" || event.event.type === "titleChanged"));
      if (catalogChange && (searchOpen || findRequest ||
          queryClient.getQueryCache().find({ queryKey: ["search"], exact: false, type: "active" }))) {
        void queryClient.invalidateQueries({ queryKey: ["search"] });
      }
      switch (event.type) {
        case "thread":
          threads.receive(event);
          if (findRequest && event.threadId === activeThreadId &&
              (event.event.type === "timelineItemDelta" || event.event.type === "timelineItemUpsert" ||
               event.event.type === "timelineItemRemove")) {
            refreshFind(event.threadId);
          }
          break;
        case "sessionsChanged":
          invalidateSessions(event.scope);
          break;
        case "catalogChanged": {
          switch (event.catalog) {
            case "projects":
              void invalidateProjects(queryClient);
              break;
            case "models":
              void queryClient.invalidateQueries({ queryKey: queryKeys.models });
              break;
            case "collaborationModes":
              void queryClient.invalidateQueries({ queryKey: queryKeys.collaborationModes });
              break;
            case "settings":
              void queryClient.invalidateQueries({ queryKey: queryKeys.settings });
              break;
          }
          break;
        }
        case "codexStatus":
          useAppStore.getState().setCodexProbe(event.probe);
          break;
        case "notification": {
          handleNotification(event.notification, ipc, savedReading(queryClient, event.notification.threadId));
          break;
        }
      }
    };

    const reportFlushFailure = (error: unknown) => {
      const app = useAppStore.getState();
      const language = resolveLanguage(app.settings?.language);
      app.showToast(errorMessage(error, (key) => translate(language, key)), "error");
    };

    void Promise.all([
      ipc.subscribe(handleCoreEvent),
      ipc.subscribeHiding(() => {
        void flushWorkspace(ipc, queryClient).catch(reportFlushFailure);
      }),
      ipc.subscribeQuitRequested((running) => {
        if (running === false) {
          void flushWorkspace(ipc, queryClient).then(() => ipc.appConfirmQuit(false)).catch(reportFlushFailure);
          return;
        }
        const app = useAppStore.getState();
        app.setSettingsOpen(false);
        app.setQuitPromptAction("quit");
        app.setQuitPromptOpen(true);
      }),
    ]).then((fns) => {
      if (!active) {
        fns.forEach((unlisten) => unlisten());
      } else {
        unlisteners = fns;
      }
    });

    return () => {
      active = false;
      clearTimeout(findTimer);
      unlisteners.forEach((unlisten) => unlisten());
      threads.dispose();
    };
  }, [ipc, queryClient]);
}
