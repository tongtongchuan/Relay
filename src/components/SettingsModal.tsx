import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import {
  Bell,
  Check,
  Download,
  Info,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Terminal,
} from "lucide-react";

import { flushWorkspace } from "../hooks/useComposerInput";
import { useI18n } from "../i18n";
import { errorMessage, normalizeError } from "../lib/errors";
import { useIpc } from "../lib/ipc/context";
import type { Theme, Language, SourceEditor, UpdateCheckResult } from "../lib/ipc";
import { approvalPresets } from "../lib/composerOptions";
import { queryKeys, useProjectsQuery, useUpdateSettings } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus, useThreadStore } from "../stores/threadStore";
import { CodexHomeSettings } from "./CodexHomeSettings";
import { Button } from "./ui/Button";
import { RelayMark } from "./ui/Logo";
import { Modal } from "./ui/Modal";
import { Badge, Spinner } from "./ui/Status";

type SettingsTab = "general" | "codex" | "approvals" | "notifications" | "about";

const THEME_OPTIONS: Array<{ value: Theme; key: string }> = [
  { value: "system", key: "settings.theme.system" },
  { value: "light", key: "settings.theme.light" },
  { value: "dark", key: "settings.theme.dark" },
];

const LANGUAGE_OPTIONS: Array<{ value: Language; key: string }> = [
  { value: "system", key: "settings.language.system" },
  { value: "zhCn", key: "settings.language.zhCn" },
  { value: "en", key: "settings.language.en" },
];

export function SettingsModal({ initialTab = "general" }: { initialTab?: SettingsTab }) {
  const { t } = useI18n();
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const open = useAppStore((state) => state.settingsOpen);
  const settings = useAppStore((state) => state.settings);
  const codexProbe = useAppStore((state) => state.codexProbe);
  const appInfo = useAppStore((state) => state.appInfo);
  const availableUpdate = useAppStore((state) => state.availableUpdate);
  const setSettingsOpen = useAppStore((state) => state.setSettingsOpen);
  const setCodexProbe = useAppStore((state) => state.setCodexProbe);
  const setAvailableUpdate = useAppStore((state) => state.setAvailableUpdate);
  const updateSettings = useUpdateSettings();
  const runningCount = useThreadStore(
    (state) =>
      Object.values(state.threads).filter((replica) =>
        isActiveTurnStatus(replica.snapshot.status),
      ).length,
  );

  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const projects = useProjectsQuery(open && tab === "notifications");
  const [customPath, setCustomPath] = useState(settings?.codexPath ?? "");
  const [pathBusy, setPathBusy] = useState(false);
  const [probeBusy, setProbeBusy] = useState(false);
  const [message, setMessage] = useState<{ tone: "error" | "success"; text: string } | null>(null);
  const [updatePhase, setUpdatePhase] = useState<"idle" | "checking" | "result" | "installing" | "done" | "error">("idle");
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);

  if (!open || !settings) return null;

  const close = () => setSettingsOpen(false);

  const update = async (patch: Parameters<typeof updateSettings.mutateAsync>[0]) => {
    setMessage(null);
    try {
      await updateSettings.mutateAsync(patch);
    } catch (error) {
      setMessage({ tone: "error", text: errorMessage(error, t) });
    }
  };

  const detect = async (): Promise<void> => {
    setProbeBusy(true);
    setMessage(null);
    try {
      const probe = await ipc.codexProbe();
      setCodexProbe(probe);
      queryClient.setQueryData(queryKeys.codexProbe, probe);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.codexDefaults }),
        queryClient.invalidateQueries({ queryKey: queryKeys.models }),
        queryClient.invalidateQueries({ queryKey: queryKeys.collaborationModes }),
      ]);
    } catch (error) {
      setMessage({ tone: "error", text: errorMessage(error, t) });
    } finally {
      setProbeBusy(false);
    }
  };

  const saveCustomPath = async (clear = false) => {
    if (pathBusy) return;
    setPathBusy(true);
    setMessage(null);
    try {
      const trimmed = customPath.trim();
      await updateSettings.mutateAsync(
        clear || !trimmed ? { clearCodexPath: true } : { codexPath: trimmed },
      );
      if (clear || !trimmed) setCustomPath("");
      const probe = await ipc.codexProbe();
      setCodexProbe(probe);
      queryClient.setQueryData(queryKeys.codexProbe, probe);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: queryKeys.models }),
        queryClient.invalidateQueries({ queryKey: queryKeys.collaborationModes }),
      ]);
      setMessage({ tone: "success", text: t("settings.pathSaved") });
    } catch (error) {
      setMessage({ tone: "error", text: errorMessage(error, t) });
    } finally {
      setPathBusy(false);
    }
  };

  const checkUpdates = async () => {
    setUpdatePhase("checking");
    setUpdateError(null);
    try {
      const result = await ipc.updaterCheck();
      setUpdateResult(result);
      setAvailableUpdate(result.configured && result.available ? result : null);
      setUpdatePhase("result");
    } catch (error) {
      setUpdateError(errorMessage(error, t));
      setUpdatePhase("error");
    }
  };

  const installUpdate = async () => {
    if (runningCount > 0) {
      const app = useAppStore.getState();
      app.setQuitPromptAction("update");
      app.setQuitPromptOpen(true);
      setSettingsOpen(false);
      return;
    }
    setUpdatePhase("installing");
    setUpdateError(null);
    try {
      await flushWorkspace(ipc, queryClient);
      await ipc.updaterInstall(false);
      setAvailableUpdate(null);
      setUpdatePhase("done");
    } catch (error) {
      if (normalizeError(error).code === "updater.confirmation_required") {
        const app = useAppStore.getState();
        app.setQuitPromptAction("update");
        app.setQuitPromptOpen(true);
        setSettingsOpen(false);
        return;
      }
      setUpdateError(errorMessage(error, t));
      setUpdatePhase("error");
    }
  };

  const tabs: Array<{ id: SettingsTab; label: string; icon: typeof SlidersHorizontal }> = [
    { id: "general", label: t("settings.tab.general"), icon: SlidersHorizontal },
    { id: "codex", label: t("settings.tab.codex"), icon: Terminal },
    { id: "approvals", label: t("settings.tab.approvals"), icon: ShieldCheck },
    { id: "notifications", label: t("settings.tab.notifications"), icon: Bell },
    { id: "about", label: t("settings.tab.about"), icon: Info },
  ];
  const displayedUpdate = updateResult ?? availableUpdate;
  const showUpdateResult =
    displayedUpdate != null && (updatePhase === "idle" || updatePhase === "result");

  return (
    <Modal
      open={open}
      onClose={close}
      title={t("settings.title")}
      size="lg"
      closeLabel={t("settings.close")}
    >
      <div className="grid gap-5 md:grid-cols-[160px_minmax(0,1fr)]">
        <nav
          role="tablist"
          aria-label={t("settings.title")}
          className="flex gap-1 overflow-x-auto pb-2 md:flex-col md:pb-0 md:pr-4"
        >
          {tabs.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              onClick={() => setTab(id)}
              className={`inline-flex shrink-0 items-center gap-2 rounded-lg px-2.5 py-2 text-left text-[13px] font-medium transition-colors ${
                tab === id
                  ? "font-semibold text-ink"
                  : "text-muted hover:bg-panel-2 hover:text-ink"
              }`}
            >
              <Icon className="h-4 w-4 shrink-0" aria-hidden="true" />
              {label}
            </button>
          ))}
        </nav>

        <div role="tabpanel" className="min-h-[342px] min-w-0 md:pr-1">
          {message ? (
            <div
              role={message.tone === "error" ? "alert" : "status"}
              className={`mb-4 rounded-xl border px-3 py-2 text-xs ${
                message.tone === "error"
                  ? "border-danger/25 bg-danger-soft text-danger"
                  : "border-success/25 bg-success-soft text-success"
              }`}
            >
              {message.text}
            </div>
          ) : null}

          {tab === "general" ? (
            <div className="space-y-7">
              <h3 className="text-lg font-semibold tracking-tight">{t("settings.general.description")}</h3>
              <section>
                <h4 className="mb-2 text-base font-bold text-ink">{t("settings.theme")}</h4>
                <div className="grid gap-2 sm:grid-cols-3">
                  {THEME_OPTIONS.map((option) => (
                    <ChoiceButton
                      key={option.value}
                      theme={option.value}
                      selected={settings.theme === option.value}
                      label={t(option.key)}
                      onClick={() => void update({ theme: option.value })}
                    />
                  ))}
                </div>
              </section>
              <section>
                <h4 className="mb-2 text-base font-bold text-ink">{t("settings.language")}</h4>
                <div className="grid gap-2 sm:grid-cols-3">
                  {LANGUAGE_OPTIONS.map((option) => (
                    <ChoiceButton
                      key={option.value}
                      selected={settings.language === option.value}
                      label={t(option.key)}
                      onClick={() => void update({ language: option.value })}
                    />
                  ))}
                </div>
              </section>
              <section>
                <label className="block text-base font-bold" htmlFor="source-editor">{t("file.editor")}</label>
                <select id="source-editor" className="mt-2 rounded-lg border border-line bg-panel px-3 py-2 text-sm"
                  value={settings.sourceEditor} disabled={updateSettings.isPending}
                  onChange={(event) => void update({ sourceEditor: event.target.value as SourceEditor })}>
                  <option value="system">{t("file.default")}</option>
                  <option value="vsCode">Visual Studio Code</option>
                  <option value="cursor">Cursor</option>
                  <option value="zed">Zed</option>
                </select>
                <p className="mt-1 text-xs text-muted">{t("file.editorHint")}</p>
              </section>
              <section>
                <h4 className="mb-2 text-base font-bold">{t("directory.root")}</h4>
                <p className="break-all text-sm">{settings.independentRoot ?? t("directory.default")}</p>
                <p className="mt-1 text-xs text-muted">{t("directory.scope")}</p>
                <div className="mt-3 flex gap-2">
                  <Button size="sm" disabled={updateSettings.isPending} onClick={() => {
                    void ipc.dialogPickDirectory().then((path) => { if (path) void update({ independentRoot: path }); })
                      .catch((error) => setMessage({ tone: "error", text: errorMessage(error, t) }));
                  }}>{t("directory.choose")}</Button>
                  {settings.independentRoot && (
                    <Button size="sm" variant="ghost" onClick={() => void update({ clearIndependentRoot: true })}>
                      {t("directory.reset")}
                    </Button>
                  )}
                </div>
              </section>
            </div>
          ) : null}

          {tab === "codex" ? (
            <div className="space-y-5">
              <div>
                <h3 className="text-sm font-semibold">{t("settings.tab.codex")}</h3>
                <p className="mt-1 text-xs leading-relaxed text-muted">
                  {t("settings.codex.description")}
                </p>
              </div>

              <div className="py-2">
                <div className="mb-3 flex items-center justify-between gap-3">
                  <div className="flex items-center gap-2 text-xs font-semibold text-ink-soft">
                    {t("settings.codex.status")}
                    <Badge
                      tone={
                        codexProbe?.status === "ready"
                          ? "success"
                          : codexProbe?.status === "versionTooOld"
                            ? "warning"
                            : "danger"
                      }
                    >
                      {codexProbe?.status === "ready"
                        ? t("app.ready")
                        : codexProbe?.status === "versionTooOld"
                          ? t("onboarding.statusVersionTooOld")
                          : codexProbe?.status === "missing"
                            ? t("onboarding.statusMissing")
                            : t("onboarding.statusError")}
                    </Badge>
                  </div>
                  <Button
                    size="sm"
                    icon={RefreshCw}
                    onClick={() => void detect()}
                    disabled={probeBusy || pathBusy}
                  >
                    {probeBusy ? t("settings.codex.detecting") : t("settings.codex.redetect")}
                  </Button>
                </div>
                <div className="grid gap-x-6 gap-y-2.5 text-xs sm:grid-cols-2">
                  <ValueRow label={t("settings.codex.executable")} value={codexProbe?.executablePath ?? "—"} mono />
                  <ValueRow label={t("settings.codex.version")} value={codexProbe?.version ?? "—"} mono />
                  <ValueRow label={t("settings.codex.login")} value={codexProbe?.loginStatus ?? "—"} />
                  <ValueRow
                    label={t("settings.codex.appServer")}
                    value={
                      codexProbe?.appServerReady
                        ? t("onboarding.available")
                        : t("onboarding.unavailable")
                    }
                  />
                </div>
                {codexProbe?.detail ? (
                  <pre className="mt-3 max-h-28 overflow-auto whitespace-pre-wrap rounded-lg border border-line bg-panel px-3 py-2 font-mono text-[10px] text-muted">
                    {codexProbe.detail}
                  </pre>
                ) : null}
                <p className="mt-3 text-[11px] leading-relaxed text-muted">
                  {t("settings.codex.authHint")}
                </p>
              </div>

              <div>
                <label htmlFor="settings-codex-path" className="mb-2 block text-xs font-semibold text-ink-soft">
                  {t("settings.codex.customPath")}
                </label>
                <div className="flex flex-wrap gap-2">
                  <input
                    id="settings-codex-path"
                    value={customPath}
                    onChange={(event) => setCustomPath(event.target.value)}
                    placeholder={t("settings.codex.customPlaceholder")}
                    spellCheck={false}
                    className="h-9 min-w-[220px] flex-1 rounded-lg border border-line bg-panel px-3 font-mono text-xs text-ink outline-none placeholder:font-sans placeholder:text-muted-2 focus:border-accent"
                  />
                  <Button
                    variant="secondary"
                    onClick={() => void saveCustomPath(false)}
                    disabled={pathBusy || probeBusy}
                  >
                    {pathBusy ? t("common.saving") : t("settings.codex.savePath")}
                  </Button>
                  <Button
                    variant="ghost"
                    onClick={() => void saveCustomPath(true)}
                    disabled={pathBusy || probeBusy}
                  >
                    {t("settings.codex.useAuto")}
                  </Button>
                </div>
              </div>

              <CodexHomeSettings settings={settings} />
            </div>
          ) : null}

          {tab === "approvals" ? (
            <div className="space-y-5">
              <div>
                <h3 className="text-sm font-semibold">{t("settings.tab.approvals")}</h3>
                <p className="mt-1 text-xs leading-relaxed text-muted">
                  {t("settings.approvals.description")}
                </p>
              </div>
              <div className="grid gap-2">
                {approvalPresets.map((preset) => {
                  const selected = settings.defaultApprovalPreset === preset;
                  return (
                    <button
                      key={preset}
                      type="button"
                      aria-pressed={selected}
                      onClick={() => void update({ defaultApprovalPreset: preset })}
                      className="flex items-start gap-3 rounded-lg px-2 py-2.5 text-left transition-colors hover:bg-panel-2"
                    >
                      <span
                        className={`mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-full border ${
                          selected ? "border-accent bg-accent" : "border-line-strong"
                        }`}
                      >
                        {selected ? <Check className="h-3 w-3 text-panel" aria-hidden="true" /> : null}
                      </span>
                      <span className="min-w-0">
                        <span className="block text-[13px] font-semibold text-ink">
                          {t(`composer.preset.${preset}`)}
                        </span>
                        <span className="mt-0.5 block text-[11px] leading-relaxed text-muted">
                          {t(`composer.presetDesc.${preset}`)}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
              <p className="py-2 text-[11px] leading-relaxed text-muted">
                {t("settings.approvals.hint")}
              </p>
            </div>
          ) : null}

          {tab === "notifications" ? (
            <div className="space-y-5">
              <section>
                <h3 className="text-sm font-semibold">{t("settings.notifications.heading")}</h3>
                <p className="mb-2 mt-1 text-xs leading-relaxed text-muted">
                  {t("settings.notifications.hint")}
                </p>
                <fieldset disabled={updateSettings.isPending} className="space-y-1">
                  {(["approval", "userInput", "turnCompleted", "queueCompleted", "goalCompleted", "turnFailed", "hideContent"] as const)
                    .map((key) => (
                      <label key={key} className="flex items-center gap-2 rounded-lg px-2 py-1.5 text-[13px] hover:bg-panel-2">
                        <input
                          type="checkbox"
                          className="size-4 accent-accent"
                          checked={settings.notifications[key]}
                          onChange={(event) => void update({
                            notifications: { ...settings.notifications, [key]: event.currentTarget.checked },
                          })}
                        />
                        {t(`settings.notifications.${key}`)}
                      </label>
                    ))}
                </fieldset>
              </section>
              <section>
                <h4 className="mb-2 text-sm font-semibold">{t("settings.notifications.mute")}</h4>
                {projects.isPending ? <Spinner /> : projects.isError ? (
                  <p role="alert" className="text-xs text-danger">{errorMessage(projects.error, t)}</p>
                ) : projects.data.length === 0 ? (
                  <p className="text-xs text-muted">{t("settings.notifications.noProjects")}</p>
                ) : (
                  <fieldset disabled={updateSettings.isPending} className="max-h-44 space-y-1 overflow-y-auto">
                    {projects.data.map((project) => {
                      const muted = settings.mutedProjectIds;
                      const path = project.folders.find((folder) => folder.id === project.primaryFolderId)?.path;
                      return (
                        <label key={project.id} className="flex items-center gap-2 rounded-lg px-2 py-1.5 text-[13px] hover:bg-panel-2">
                          <input
                            type="checkbox"
                            className="size-4 shrink-0 accent-accent"
                            checked={muted.includes(project.id)}
                            onChange={(event) => void update({
                              mutedProjectIds: event.currentTarget.checked
                                ? [...muted, project.id]
                                : muted.filter((id) => id !== project.id),
                            })}
                          />
                          <span className="min-w-0">
                            <span className="block truncate">{project.displayName}</span>
                            <span className="block truncate text-xs text-muted" title={path}>{path}</span>
                          </span>
                        </label>
                      );
                    })}
                  </fieldset>
                )}
              </section>
            </div>
          ) : null}

          {tab === "about" ? (
            <div className="space-y-5">
              <div className="flex items-center gap-3">
                <RelayMark className="size-10" />
                <div>
                  <h3 className="text-sm font-semibold">{t("app.name")}</h3>
                  <p className="text-xs text-muted">{t("settings.about.description")}</p>
                </div>
              </div>
              <div className="grid gap-2 py-2 text-xs sm:grid-cols-2">
                <ValueRow label={t("settings.about.version")} value={appInfo?.version ?? "—"} mono />
                <ValueRow label={t("settings.about.platform")} value={appInfo?.platform ?? "—"} mono />
              </div>
              <div className="py-2">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="text-xs font-semibold text-ink-soft">
                    {t("settings.about.updates")}
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={Download}
                    onClick={() => void checkUpdates()}
                    disabled={updatePhase === "checking" || updatePhase === "installing"}
                  >
                    {updatePhase === "checking"
                      ? t("settings.about.checking")
                      : t("settings.about.checkUpdates")}
                  </Button>
                </div>

                {showUpdateResult && displayedUpdate ? (
                  <div className="mt-3 space-y-2 py-2.5 text-xs">
                    {!displayedUpdate.configured ? (
                      <div className="text-muted">
                        {displayedUpdate.message || t("settings.about.notConfigured")}
                      </div>
                    ) : displayedUpdate.available ? (
                      <>
                        <div className="font-medium text-ink">
                          {t("settings.about.available", {
                            version: displayedUpdate.version ?? "",
                          })}
                        </div>
                        {displayedUpdate.notes ? (
                          <div className="whitespace-pre-wrap text-[11px] leading-relaxed text-muted">
                            {displayedUpdate.notes}
                          </div>
                        ) : null}
                        <Button
                          variant="primary"
                          size="sm"
                          onClick={() => void installUpdate()}
                        >
                          {t("settings.about.install")}
                        </Button>
                      </>
                    ) : (
                      <div className="text-success">{t("settings.about.upToDate")}</div>
                    )}
                  </div>
                ) : null}
                {updatePhase === "installing" ? (
                  <div className="mt-3 flex items-center gap-2 text-xs text-muted">
                    <Spinner className="h-3.5 w-3.5" />
                    {t("settings.about.installing")}
                  </div>
                ) : null}
                {updatePhase === "done" ? (
                  <div className="mt-3 text-xs text-success">{t("settings.about.installed")}</div>
                ) : null}
                {updatePhase === "error" && updateError ? (
                  <div role="alert" className="mt-3 text-xs text-danger">
                    {updateError}
                  </div>
                ) : null}
              </div>
              <p className="text-[11px] leading-relaxed text-muted">
                {t("settings.about.privacy")}
              </p>
            </div>
          ) : null}
        </div>
      </div>
    </Modal>
  );
}

function ThemePreview({ theme }: { theme: Theme }) {
  const modes = theme === "system" ? ["light", "dark"] : [theme];

  return (
    <span aria-hidden="true" className="relative mb-2 block h-20 overflow-hidden rounded-lg border border-line">
      {modes.map((mode) => (
        <span
          key={mode}
          data-theme={mode}
          className={`absolute inset-0 flex bg-canvas ${mode === "dark" && theme === "system" ? "[clip-path:inset(0_0_0_50%)]" : ""}`}
        >
          <span className="flex w-1/4 flex-col gap-1.5 bg-rail p-1.5">
            <span className="h-2 w-2 rounded-sm bg-accent" />
            <span className="h-1 rounded-full bg-line-strong" />
            <span className="h-1 rounded-full bg-accent/50" />
            <span className="h-1 w-3/4 rounded-full bg-line-strong" />
          </span>
          <span className="flex flex-1 flex-col gap-1.5 p-2">
            <span className="h-2 w-2/3 self-end rounded border border-line-strong bg-rail" />
            <span className="h-1 w-4/5 rounded-full bg-ink/30" />
            <span className="h-1 w-1/2 rounded-full bg-ink/20" />
            <span className="mt-auto flex justify-end rounded-md border border-line-strong p-1">
              <span className="size-2 rounded-full bg-accent" />
            </span>
          </span>
        </span>
      ))}
    </span>
  );
}

function ChoiceButton({
  theme,
  selected,
  label,
  onClick,
}: {
  theme?: Theme;
  selected: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={onClick}
      className={`rounded-lg text-[13px] transition-colors hover:bg-panel-2 ${theme ? "p-1" : "h-10 px-1"} ${
        selected ? "font-medium text-ink" : "text-ink-soft"
      }`}
    >
      {theme ? <ThemePreview theme={theme} /> : null}
      <span className="flex items-center justify-between px-1">
        {label}
        {selected ? <Check className="size-4" aria-hidden="true" /> : null}
      </span>
    </button>
  );
}

function ValueRow({
  label,
  value,
  mono,
}: {
  label: string;
  value: string;
  mono?: boolean;
}) {
  return (
    <div className="min-w-0">
      <div className="text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
        {label}
      </div>
      <div className={`mt-0.5 truncate text-xs text-ink-soft ${mono ? "font-mono" : ""}`} title={value}>
        {value}
      </div>
    </div>
  );
}
