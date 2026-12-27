import { useEffect, useRef } from "react";

import { useCoreEvents } from "./hooks/useCoreEvents";
import { useShortcuts } from "./hooks/useShortcuts";
import { useThreadActions } from "./hooks/useThreadActions";
import { useTheme } from "./hooks/useTheme";
import { useI18n } from "./i18n";
import { errorMessage } from "./lib/errors";
import type { CodexProbe } from "./lib/ipc";
import { useIpc } from "./lib/ipc/context";
import {
  useAppInfoQuery,
  useCodexProbeQuery,
  useSettingsQuery,
} from "./lib/queries";
import { useAppStore } from "./stores/appStore";
import { Onboarding } from "./components/Onboarding";
import { QuitConfirmModal } from "./components/QuitConfirmModal";
import { SettingsModal } from "./components/SettingsModal";
import { Workspace } from "./components/Workspace";
import { Button } from "./components/ui/Button";
import { RelayMark } from "./components/ui/Logo";
import { Spinner } from "./components/ui/Status";
import { ToastViewport } from "./components/ui/Toast";

export default function App() {
  const { t, language } = useI18n();
  const ipc = useIpc();
  const appInfoQuery = useAppInfoQuery();
  const settingsQuery = useSettingsQuery();
  const probeQuery = useCodexProbeQuery();
  const actions = useThreadActions();

  const settings = useAppStore((state) => state.settings);
  const codexProbe = useAppStore((state) => state.codexProbe);
  const setSettings = useAppStore((state) => state.setSettings);
  const setCodexProbe = useAppStore((state) => state.setCodexProbe);
  const setAppInfo = useAppStore((state) => state.setAppInfo);
  const activeThreadId = useAppStore((state) => state.activeThreadId);
  const activeSubagent = useAppStore((state) => state.activeSubagent);
  const settingsOpen = useAppStore((state) => state.settingsOpen);
  const quitPromptOpen = useAppStore((state) => state.quitPromptOpen);
  const updateCheckStartedRef = useRef(false);

  useCoreEvents();
  const theme = useTheme(settings?.theme);

  useEffect(() => {
    const active = activeSubagent?.childThreadId ?? activeThreadId;
    void ipc.appSetActiveThread(active).catch(() => undefined);
  }, [activeSubagent, activeThreadId, ipc]);

  useEffect(() => {
    document.documentElement.lang = language === "zhCn" ? "zh-CN" : "en";
  }, [language]);

  useEffect(() => {
    if (appInfoQuery.data) setAppInfo(appInfoQuery.data);
  }, [appInfoQuery.data, setAppInfo]);

  useEffect(() => {
    if (settingsQuery.data) setSettings(settingsQuery.data);
  }, [settingsQuery.data, setSettings]);

  useEffect(() => {
    if (probeQuery.data) setCodexProbe(probeQuery.data);
  }, [probeQuery.data, setCodexProbe]);

  useEffect(() => {
    if (!settings || updateCheckStartedRef.current) return;
    updateCheckStartedRef.current = true;
    void ipc
      .updaterCheck()
      .then((result) => {
        if (!result.configured || !result.available) return;
        const app = useAppStore.getState();
        app.setAvailableUpdate(result);
        app.showToast(
          t("settings.about.updateAvailableToast", { version: result.version ?? "" }),
          "info",
          6000,
        );
      })
      .catch(() => undefined);
  }, [ipc, settings, t]);

  const effectiveProbe: CodexProbe | null =
    codexProbe ??
    probeQuery.data ??
    (probeQuery.isError
      ? {
          status: "error",
          executablePath: null,
          version: null,
          minimumVersion: "0.179.0",
          loginStatus: null,
          appServerReady: false,
          detail: errorMessage(probeQuery.error, t),
        }
      : null);

  const ready = effectiveProbe?.status === "ready";
  useShortcuts(actions, ready);

  if (appInfoQuery.isLoading || settingsQuery.isLoading || probeQuery.isLoading) {
    return (
      <main className="flex h-full items-center justify-center bg-canvas">
        <div className="flex flex-col items-center gap-3 text-muted">
          <RelayMark className="h-12 w-12" />
          <div className="flex items-center gap-2 text-xs">
            <Spinner className="h-3.5 w-3.5" />
            {t("app.loading")}
          </div>
        </div>
      </main>
    );
  }

  if (settingsQuery.isError && !settings) {
    return (
      <main className="flex h-full items-center justify-center bg-canvas p-6">
        <div className="max-w-md rounded-2xl border border-line bg-panel p-6 text-center shadow-[var(--shadow)]">
          <RelayMark className="mx-auto size-11" />
          <h1 className="mt-4 text-base font-semibold">{t("app.loadingFailed")}</h1>
          <p className="mt-2 text-xs text-muted">{errorMessage(settingsQuery.error, t)}</p>
          <Button
            variant="primary"
            className="mt-4"
            onClick={() => {
              void settingsQuery.refetch();
              void probeQuery.refetch();
            }}
          >
            {t("app.retry")}
          </Button>
        </div>
      </main>
    );
  }

  if (!ready) {
    return (
      <>
        <Onboarding
          probe={
            effectiveProbe ?? {
              status: "error",
              executablePath: null,
              version: null,
              minimumVersion: "0.179.0",
              loginStatus: null,
              appServerReady: false,
              detail: null,
            }
          }
        />
        {settingsOpen ? <SettingsModal initialTab="codex" /> : null}
        {quitPromptOpen ? <QuitConfirmModal /> : null}
        <ToastViewport />
      </>
    );
  }

  return (
    <>
      {settingsOpen ? <SettingsModal /> : null}
      <Workspace dark={theme === "dark"} />
      {quitPromptOpen ? <QuitConfirmModal /> : null}
      <ToastViewport />
    </>
  );
}
