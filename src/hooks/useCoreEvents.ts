import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { resolveLanguage, translate } from "../i18n";
import { errorMessage } from "../lib/errors";
import { flushWorkspace } from "./useComposerInput";
import { queryKeys } from "../lib/queries";
import type { AppNotification, CoreEvent, ReadingState, RelayIpc, SessionScope, SessionSummary } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { updateReading } from "../stores/reading";
import { createThreadSync } from "../stores/threadSync";
import { useIpc } from "../lib/ipc/context";

export function handleNotification(
  notification: AppNotification, ipc: RelayIpc, saved?: ReadingState | null,
) {
  // Approval and question badges belong to pendingRequests. The mounted
  // timeline acknowledges completions only after the reply is actually seen.
  if (notification.kind !== "turnCompleted" && notification.kind !== "turnFailed") return;
  updateReading(ipc, notification.threadId, { autoUnread: true }, saved);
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

    const threads = createThreadSync(ipc, invalidateSessions);

    const handleCoreEvent = (event: CoreEvent) => {
      if (!active) return;
      switch (event.type) {
        case "thread":
          threads.receive(event);
          break;
        case "sessionsChanged":
          invalidateSessions(event.scope);
          break;
        case "catalogChanged": {
          switch (event.catalog) {
            case "projects":
              void queryClient.invalidateQueries({ queryKey: queryKeys.projects });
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
          const id = event.notification.threadId;
          const stored = queryClient.getQueriesData<SessionSummary[]>({ queryKey: ["sessions"] })
            .flatMap(([, rows]) => rows ?? [])
            .find(({ session }) => session.threadId === id)?.session.readingState;
          handleNotification(event.notification, ipc, stored);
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
      unlisteners.forEach((unlisten) => unlisten());
      threads.dispose();
    };
  }, [ipc, queryClient]);
}
