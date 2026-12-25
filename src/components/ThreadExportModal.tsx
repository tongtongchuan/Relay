import { useState, type ReactNode } from "react";
import { FileDown } from "lucide-react";

import { ThreadExportContext, type ExportTarget } from "../hooks/useThreadExport";
import { useI18n } from "../i18n";
import { errorMessage, normalizeError } from "../lib/errors";
import type { ExportOptions } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { useAppStore } from "../stores/appStore";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

export function ThreadExportProvider({ children }: { children: ReactNode }) {
  const [target, setTarget] = useState<ExportTarget | null>(null);
  return (
    <ThreadExportContext value={{ request: setTarget, open: !!target }}>
      {children}
      {target && <ThreadExportModal target={target} onClose={() => setTarget(null)} />}
    </ThreadExportContext>
  );
}

function ThreadExportModal({ target, onClose }: { target: ExportTarget; onClose: () => void }) {
  const ipc = useIpc();
  const { t } = useI18n();
  const [options, setOptions] = useState<ExportOptions>({
    timestamps: false, reasoning: false, tools: false, fileChanges: false,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const save = async () => {
    setBusy(true);
    setError("");
    try {
      if (await ipc.threadExport(target.threadId, options)) {
        useAppStore.getState().showToast(t("export.success"), "success");
      }
      onClose();
    } catch (cause) {
      setError(normalizeError(cause).code === "io.error" ? t("export.writeFailed") : errorMessage(cause, t));
      setBusy(false);
    }
  };

  return (
    <Modal
      open size="sm" title={t("export.title")}
      description={<span className="block truncate">{target.title || t("thread.untitled")}</span>}
      onClose={busy ? undefined : onClose}
      closeLabel={t("common.close")}
      footer={<>
        <Button variant="ghost" disabled={busy} onClick={onClose}>{t("common.cancel")}</Button>
        <Button icon={FileDown} variant="primary" disabled={busy} onClick={() => void save()}>
          {t(busy ? "export.busy" : "export.save")}
        </Button>
      </>}
    >
      <p className="text-sm leading-relaxed text-ink-soft">{t("export.contents")}</p>
      <fieldset className="mt-4 space-y-2.5" disabled={busy}>
        <legend className="mb-2 text-xs font-medium text-muted">{t("export.optional")}</legend>
        {(["timestamps", "reasoning", "tools", "fileChanges"] as const).map((key) => (
          <label key={key} className="flex items-center gap-2.5 text-sm">
            <input type="checkbox" className="size-4 accent-accent" checked={options[key]}
              onChange={(event) => setOptions({ ...options, [key]: event.target.checked })} />
            {t(`export.${key}`)}
          </label>
        ))}
      </fieldset>
      {error && <p className="mt-4 text-sm text-danger" role="alert">{error}</p>}
    </Modal>
  );
}
