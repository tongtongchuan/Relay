import { useState } from "react";
import { FolderOpen } from "lucide-react";

import { useQueryClient } from "@tanstack/react-query";
import { flushWorkspace } from "../hooks/useComposerInput";
import { useAppStore } from "../stores/appStore";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { AppSettings } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { useUpdateSettings } from "../lib/queries";
import { Button } from "./ui/Button";

export function CodexHomeSettings({ settings }: { settings: AppSettings }) {
  const { t } = useI18n();
  const ipc = useIpc();
  const update = useUpdateSettings();
  const [input, setInput] = useState(settings.codexHome ?? "");
  const [error, setError] = useState<string | null>(null);
  const [choosing, setChoosing] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const queryClient = useQueryClient();
  const busy = update.isPending || choosing || restarting;
  const current = settings.activeCodexHome;
  const next = settings.nextCodexHome;
  const pending = next && (current?.path !== next.path || current.source !== next.source);
  const path = input.trim() ? input : "";
  const dirty = path !== (settings.codexHome ?? "");

  const choose = async () => {
    setChoosing(true);
    setError(null);
    try {
      const path = await ipc.dialogPickDirectory();
      if (path !== null) setInput(path);
    } catch (cause) {
      setError(errorMessage(cause, t));
    } finally {
      setChoosing(false);
    }
  };

  const save = async (path: string, restart = false) => {
    if (busy) return;
    setError(null);
    try {
      if (dirty || !restart) {
        const result = await update.mutateAsync(path ? { codexHome: path } : { clearCodexHome: true });
        setInput(result.codexHome ?? "");
      }
      if (!restart) return;
      setRestarting(true);
      await flushWorkspace(ipc, queryClient);
      if (!await ipc.appRestart(false)) {
        const app = useAppStore.getState();
        app.setQuitPromptAction("restart");
        app.setQuitPromptOpen(true);
      }
    } catch (cause) {
      setError(errorMessage(cause, t));
    } finally {
      setRestarting(false);
    }
  };

  return (
    <section className="space-y-3 border-t border-line pt-4">
      <div>
        <label htmlFor="settings-codex-home" className="text-sm font-semibold">CODEX_HOME</label>
        <p className="mt-1 text-xs leading-relaxed text-muted" id="codex-home-hint">
          {t("settings.home.hint")}
        </p>
      </div>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
        {current && (
          <>
            <dt className="text-muted">{t("settings.home.current")} · {t(`settings.home.${current.source}`)}</dt>
            <dd className="break-all whitespace-pre-wrap font-mono">{current.path}</dd>
          </>
        )}
        {pending && (
          <>
            <dt className="text-accent">{t("settings.home.next")} · {t(`settings.home.${next.source}`)}</dt>
            <dd className="break-all whitespace-pre-wrap font-mono text-accent">{next.path}</dd>
          </>
        )}
      </dl>
      <form className="flex items-center gap-2" onSubmit={(event) => {
        event.preventDefault();
        if (dirty) void save(path);
      }}>
        <input
          id="settings-codex-home"
          aria-describedby="codex-home-hint"
          value={input}
          disabled={busy}
          onChange={(event) => { setInput(event.target.value); setError(null); }}
          placeholder={t("settings.home.placeholder")}
          spellCheck={false}
          className="h-8 min-w-0 flex-1 rounded-lg border border-line bg-panel px-3 font-mono text-xs text-ink outline-none placeholder:font-sans placeholder:text-muted-2 focus:border-accent"
        />
        <Button size="sm" icon={FolderOpen} onClick={() => void choose()} disabled={busy}>
          {t("settings.home.choose")}
        </Button>
        <Button size="sm" type="submit" variant="primary" disabled={busy || !dirty}>
          {update.isPending ? t("common.saving") : t("common.save")}
        </Button>
        <Button size="sm" variant="ghost" disabled={busy || (!settings.codexHome && !input)} onClick={() => {
          setError(null);
          if (settings.codexHome) void save("");
          else setInput("");
        }}>
          {t("directory.reset")}
        </Button>
      </form>
      {(dirty || pending) && (
        <Button size="sm" variant="secondary" onClick={() => void save(path, true)} disabled={busy}>
          {t(dirty ? "settings.home.saveRestart" : "settings.home.restartNow")}
        </Button>
      )}
      {error && <p role="alert" className="text-xs text-danger">{error}</p>}
      {pending && <p role="status" className="text-xs leading-relaxed text-muted">{t("settings.home.restart")}</p>}
    </section>
  );
}
