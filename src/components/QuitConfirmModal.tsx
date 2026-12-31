import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { flushWorkspace } from "../hooks/useComposerInput";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import { useIpc } from "../lib/ipc/context";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus, useThreadStore } from "../stores/threadStore";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

export function QuitConfirmModal({ runningCount }: { runningCount?: number } = {}) {
  const { t } = useI18n();
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const open = useAppStore((state) => state.quitPromptOpen);
  const action = useAppStore((state) => state.quitPromptAction);
  const setOpen = useAppStore((state) => state.setQuitPromptOpen);
  const storedRunningCount = useThreadStore(
    (state) =>
      Object.values(state.threads).filter((replica) =>
        isActiveTurnStatus(replica.snapshot.status),
      ).length,
  );
  // The runtime can keep queues for conversations the webview hasn't opened.
  const queue = useQuery({
    queryKey: ["quit-queue", action],
    queryFn: () => ipc.appHasQueue(),
    enabled: open,
    gcTime: 0,
    retry: false,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (!open) return null;

  const isUpdate = action === "update";
  const restart = action === "restart";
  const activeCount = runningCount ?? storedRunningCount;

  const confirm = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await flushWorkspace(ipc, queryClient);
      if (isUpdate) await ipc.updaterInstall(true);
      else if (restart) await ipc.appRestart(true);
      else await ipc.appConfirmQuit();
      setBusy(false);
    } catch (cause) {
      setError(errorMessage(cause, t));
      setBusy(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={busy ? undefined : () => setOpen(false)}
      title={restart ? t("quit.restartTitle") : isUpdate ? t("quit.updateTitle") : t("quit.title")}
      size="sm"
      closeLabel={t("common.close")}
      footer={
        <>
          <Button variant="ghost" onClick={() => setOpen(false)} disabled={busy}>
            {t("common.cancel")}
          </Button>
          <Button
            variant={isUpdate ? "primary" : "danger"}
            onClick={() => void confirm()}
            disabled={busy || queue.isFetching}
          >
            {busy
              ? isUpdate
                ? t("quit.installing")
                : t("quit.quitting")
              : isUpdate
                ? t("quit.updateConfirm")
                : t(restart ? "settings.home.restartNow" : "quit.confirm")}
          </Button>
        </>
      }
    >
      {(activeCount > 0 || !queue.data) && <p className="text-sm leading-relaxed text-ink-soft">
        {isUpdate
          ? activeCount <= 1
            ? t("quit.updateBodyOne")
            : t("quit.updateBody", { count: activeCount })
          : activeCount <= 1
            ? t("quit.bodyOne")
            : t("quit.body", { count: activeCount })}
      </p>}
      {(queue.data || queue.isError) && (
        <p className="mt-2 text-sm leading-relaxed text-warning">{t("quit.queue")}</p>
      )}
      {error ? (
        <div role="alert" className="mt-3 rounded-lg border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger">
          {error}
        </div>
      ) : null}
    </Modal>
  );
}
