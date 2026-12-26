import { useEffect } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { resolveLanguage, translate } from "../i18n";
import { errorMessage } from "../lib/errors";
import { flushDrafts } from "./useComposerInput";
import { queryKeys } from "../lib/queries";
import type { AppNotification, CoreEvent, SessionScope } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { createThreadSync } from "../stores/threadSync";
import { useIpc } from "../lib/ipc/context";

function isWindowInForeground(): boolean {
  if (typeof document === "undefined") return false;
  if (document.visibilityState === "hidden") return false;
  if (typeof document.hasFocus === "function" && !document.hasFocus()) return false;
  return true;
}

export function handleNotification(notification: AppNotification): void {
  const app = useAppStore.getState();
  const isForeground =
    isWindowInForeground() && notification.threadId === app.activeThreadId;
  if (isForeground) return;
  app.markUnread(notification.threadId);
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
              void queryClient.invalidateQueries({ queryKey: ["location"] });
              void queryClient.invalidateQueries({ queryKey: queryKeys.codexDefaults });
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
        case "notification":
          handleNotification(event.notification);
          break;
      }
    };

    void Promise.all([
      ipc.subscribe(handleCoreEvent),
      ipc.subscribeQuitRequested((running) => {
        if (running === false) {
          void flushDrafts(ipc).then(() => ipc.appConfirmQuit(false)).catch((error) => {
            const app = useAppStore.getState();
            const language = resolveLanguage(app.settings?.language);
            app.showToast(errorMessage(error, (key) => translate(language, key)), "error");
          });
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
