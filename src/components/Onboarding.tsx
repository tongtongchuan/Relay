import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  RefreshCw,
  Settings,
  Terminal,
} from "lucide-react";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import { useIpc } from "../lib/ipc/context";
import { queryKeys, useUpdateSettings } from "../lib/queries";
import type { CodexProbe, CodexProbeStatus } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { Button } from "./ui/Button";
import { CopyButton } from "./ui/CopyButton";
import { RelayMark } from "./ui/Logo";
import { LocalWorkspace } from "./LocalWorkspace";
import { Badge } from "./ui/Status";

function statusKey(status: CodexProbeStatus): {
  title: string;
  description: string;
  badgeTone: "danger" | "warning" | "neutral";
  statusLabel: string;
} {
  switch (status) {
    case "missing":
      return {
        title: "onboarding.titleMissing",
        description: "onboarding.descriptionMissing",
        badgeTone: "danger",
        statusLabel: "onboarding.statusMissing",
      };
    case "versionTooOld":
      return {
        title: "onboarding.titleVersionTooOld",
        description: "onboarding.descriptionVersionTooOld",
        badgeTone: "warning",
        statusLabel: "onboarding.statusVersionTooOld",
      };
    case "error":
      return {
        title: "onboarding.titleError",
        description: "onboarding.descriptionError",
        badgeTone: "danger",
        statusLabel: "onboarding.statusError",
      };
    case "ready":
    default:
      return {
        title: "onboarding.titleError",
        description: "onboarding.descriptionError",
        badgeTone: "neutral",
        statusLabel: "app.ready",
      };
  }
}

function CopyCommand({ command }: { command: string }) {
  const { t } = useI18n();
  return (
    <div className="flex items-center gap-2 rounded-lg bg-code-bg px-3 py-2 font-mono text-[13px]">
      <code className="min-w-0 flex-1 overflow-x-auto whitespace-nowrap">{command}</code>
      <CopyButton text={command} label={t("onboarding.copyCommand")} />
    </div>
  );
}

export function Onboarding({ probe }: { probe: CodexProbe }) {
  const { t } = useI18n();
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const settings = useAppStore((state) => state.settings);
  const setCodexProbe = useAppStore((state) => state.setCodexProbe);
  const setSettingsOpen = useAppStore((state) => state.setSettingsOpen);
  const updateSettings = useUpdateSettings();

  const [customPath, setCustomPath] = useState(settings?.codexPath ?? "");
  const [offline, setOffline] = useState(false);
  const [checking, setChecking] = useState(false);
  const [savingPath, setSavingPath] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  const info = statusKey(probe.status);
  const minVersion = probe.minimumVersion || "0.179.0";

  const detect = async () => {
    if (checking) return;
    setChecking(true);
    setFormError(null);
    try {
      const next = await ipc.codexProbe();
      setCodexProbe(next);
      queryClient.setQueryData(queryKeys.codexProbe, next);
    } catch (error) {
      setFormError(errorMessage(error, t));
    } finally {
      setChecking(false);
    }
  };

  const savePath = async () => {
    if (savingPath) return;
    setSavingPath(true);
    setFormError(null);
    try {
      const trimmed = customPath.trim();
      await updateSettings.mutateAsync(
        trimmed ? { codexPath: trimmed } : { clearCodexPath: true },
      );
      const next = await ipc.codexProbe();
      setCodexProbe(next);
      queryClient.setQueryData(queryKeys.codexProbe, next);
    } catch (error) {
      setFormError(errorMessage(error, t));
    } finally {
      setSavingPath(false);
    }
  };

  return (
    <main className="flex h-full min-h-0 flex-col items-center overflow-auto bg-canvas p-6">
      <section className="relay-fade-in my-auto w-full max-w-2xl">
        {offline && <LocalWorkspace onClose={() => setOffline(false)} />}
        <div className="px-7 pt-7">
          <div className="flex items-start gap-4">
            <RelayMark className="size-10 shrink-0" />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <h1 className="text-lg font-semibold tracking-[-0.02em]">
                  {t(info.title, { minimum: minVersion })}
                </h1>
                <Badge tone={info.badgeTone}>{t(info.statusLabel)}</Badge>
              </div>
              <p className="mt-1.5 max-w-xl text-sm leading-relaxed text-muted">
                {t(info.description, { minimum: minVersion })}
              </p>
            </div>
          </div>
        </div>

        <div className="space-y-6 px-7 py-6">
          <div>
            <h2 className="mb-2.5 text-xs font-semibold uppercase tracking-[0.08em] text-muted">
              {t("onboarding.setupSteps")}
            </h2>
            <div className="space-y-3">
              {probe.status === "missing" ? (
                <div className="space-y-2">
                  <div className="flex items-center gap-2 text-xs font-medium text-ink-soft">
                    <Terminal className="h-3.5 w-3.5 text-accent" aria-hidden="true" />
                    {t("onboarding.installCodex")}
                  </div>
                  <CopyCommand command="npm install -g @openai/codex" />
                </div>
              ) : null}

              {probe.status === "versionTooOld" ? (
                <div className="space-y-2">
                  <div className="flex items-center gap-2 text-xs font-medium text-ink-soft">
                    <Terminal className="h-3.5 w-3.5 text-accent" aria-hidden="true" />
                    {t("onboarding.upgradeCodex")}
                  </div>
                  <CopyCommand command="npm install -g @openai/codex@latest" />
                </div>
              ) : null}

              {probe.status === "error" && probe.detail ? (
                <div className="rounded-xl border border-danger/20 bg-danger-soft px-3 py-2.5 text-xs text-danger">
                  <div className="mb-1 flex items-center gap-1.5 font-medium">
                    <AlertTriangle className="h-3.5 w-3.5" aria-hidden="true" />
                    {t("onboarding.detail")}
                  </div>
                  <pre className="max-h-28 overflow-auto whitespace-pre-wrap font-mono text-[11px] leading-relaxed">
                    {probe.detail}
                  </pre>
                </div>
              ) : null}
            </div>
          </div>

          <details className="px-1 text-[13px]">
            <summary className="cursor-pointer py-3 font-medium">{t("onboarding.detail")}</summary>
            <div className="grid gap-x-6 gap-y-3 pb-4 text-xs sm:grid-cols-2">
              <DiagnosticRow label={t("onboarding.statusLabel")} value={t(info.statusLabel)} />
              <DiagnosticRow
                label={t("onboarding.detectedVersion")}
                value={probe.version ?? "—"}
                mono
              />
              <DiagnosticRow
                label={t("onboarding.appServer")}
                value={
                  probe.appServerReady ? t("onboarding.available") : t("onboarding.unavailable")
                }
                tone={probe.appServerReady ? "success" : "warning"}
              />
              <DiagnosticRow
                label={t("onboarding.loginStatus")}
                value={probe.loginStatus ?? "—"}
              />
              <DiagnosticRow
                label={t("onboarding.detectedPath")}
                value={probe.executablePath ?? "—"}
                mono
                className="sm:col-span-2"
              />
            </div>
          </details>

          {formError ? (
            <div role="alert" className="rounded-xl border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger">
              {formError}
            </div>
          ) : null}

          <div>
            <label
              htmlFor="onboarding-custom-path"
              className="mb-1.5 block text-xs font-medium text-ink-soft"
            >
              {t("onboarding.customPath")}
            </label>
            <div className="flex gap-2">
              <input
                id="onboarding-custom-path"
                value={customPath}
                onChange={(event) => setCustomPath(event.target.value)}
                placeholder={t("onboarding.customPathPlaceholder")}
                spellCheck={false}
                className="h-9 min-w-0 flex-1 rounded-lg border border-line bg-panel px-3 font-mono text-xs text-ink outline-none transition-colors placeholder:font-sans placeholder:text-muted-2 focus:border-accent"
              />
              <Button
                variant="secondary"
                onClick={() => void savePath()}
                disabled={savingPath || checking}
              >
                {savingPath ? t("common.saving") : t("onboarding.saveAndRedetect")}
              </Button>
            </div>
            <p className="mt-1.5 text-[11px] leading-relaxed text-muted">
              {t("onboarding.customPathHint")}
            </p>
          </div>

          <div className="flex items-center justify-between gap-3 pt-5">
            <span className="text-[11px] text-muted">{t("app.tagline")}</span>
            <div className="flex flex-wrap items-center gap-2">
              <Button variant="secondary" onClick={() => setOffline(true)}>{t("offline.open")}</Button>
              <Button
                variant="secondary"
                icon={Settings}
                onClick={() => setSettingsOpen(true)}
              >
                {t("onboarding.settings")}
              </Button>
              <Button
                variant="primary"
                icon={RefreshCw}
                onClick={() => void detect()}
                disabled={checking || savingPath}
              >
                {checking ? t("onboarding.redetecting") : t("onboarding.redetect")}
              </Button>
            </div>
          </div>
        </div>
      </section>
    </main>
  );
}

function DiagnosticRow({
  label,
  value,
  mono,
  tone,
  className,
}: {
  label: string;
  value: string;
  mono?: boolean;
  tone?: "success" | "warning";
  className?: string;
}) {
  return (
    <div className={className}>
      <div className="text-xs font-medium text-muted">
        {label}
      </div>
      <div
        className={`mt-0.5 break-all text-xs ${
          mono ? "font-mono" : ""
        } ${
          tone === "success"
            ? "text-success"
            : tone === "warning"
              ? "text-warning"
              : "text-ink-soft"
        }`}
      >
        {value}
      </div>
    </div>
  );
}
