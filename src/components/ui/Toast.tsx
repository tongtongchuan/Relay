import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";

import { cn } from "../../lib/cn";
import { useI18n } from "../../i18n";
import { useAppStore } from "../../stores/appStore";

export function ToastViewport() {
  const { t } = useI18n();
  const toast = useAppStore((state) => state.toast);
  const clearToast = useAppStore((state) => state.clearToast);
  if (!toast) return null;
  const Icon =
    toast.tone === "error" ? AlertCircle : toast.tone === "success" ? CheckCircle2 : Info;
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-[70] max-w-sm relay-fade-in">
      <div
        role="status"
        className={cn(
          "pointer-events-auto flex items-center gap-2.5 rounded-xl border px-3.5 py-2.5 text-xs shadow-[var(--shadow)]",
          toast.tone === "error"
            ? "border-danger/25 bg-danger-soft text-danger"
            : toast.tone === "success"
              ? "border-success/25 bg-success-soft text-success"
              : "border-line bg-panel text-ink",
        )}
      >
        <Icon className="h-4 w-4 shrink-0" aria-hidden="true" />
        <span className="min-w-0 flex-1">{toast.message}</span>
        <button
          type="button"
          onClick={clearToast}
          className="rounded p-0.5 opacity-60 hover:opacity-100"
          aria-label={t("common.dismiss")}
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
