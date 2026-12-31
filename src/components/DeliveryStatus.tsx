import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pause, Play } from "lucide-react";

import { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { ConversationTarget, DeliveryReceipt, QueuedMessage, ReceiptAction } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { Button } from "./ui/Button";

export function QueueControls({ head, disabled }: { head: QueuedMessage; disabled: boolean }) {
  const { t } = useI18n();
  const ipc = useIpc();
  const pause = head.pause;
  const context = pause?.type === "configuration" ? pause.context : undefined;
  const change = useMutation({
    mutationFn: () => pause
      ? ipc.threadQueueResume(head.threadId, context)
      : ipc.threadQueuePause(head.threadId),
  });

  return <>
    {!head.deliveryUncertain && (
      <Button size="xs" variant="ghost" icon={pause ? Play : Pause}
        disabled={disabled || change.isPending} onClick={() => change.mutate()}>
        {t(context ? "queue.confirm" : pause ? "queue.resume" : "queue.pause")}
      </Button>
    )}
    {pause && (
      <span role="status" className="break-all text-xs text-warning">
        {context
          ? t("queue.configuration", {
            folder: context.cwd,
            roots: context.roots.join(", "),
            preset: t(`composer.preset.${context.approvalPreset}`),
          })
          : t(`queue.${pause.type}`)}
      </span>
    )}
    {change.isError && <span role="alert" className="text-xs text-danger">{errorMessage(change.error, t)}</span>}
  </>;
}

interface RecoveryProps {
  target: ConversationTarget;
  queue: QueuedMessage[];
  busy: boolean;
  archived: boolean;
  onSettled: (revision: number) => void;
}

export function DeliveryRecovery({ target, queue, busy, archived, onSettled }: RecoveryProps) {
  const { t } = useI18n();
  const { ipc, selectThread } = useThreadActions();
  const client = useQueryClient();
  const uncertain = queue.find((item) => item.deliveryUncertain)?.id;
  const { data } = useQuery({
    queryKey: ["delivery-receipts", target, uncertain ?? null],
    queryFn: () => ipc.deliveryReceipts(target),
    enabled: !busy && !archived,
    staleTime: 0,
  });
  const [confirm, setConfirm] = useState<string>();
  const { mutate, isPending, error } = useMutation({
    mutationFn: ({ receipt, action }: { receipt: DeliveryReceipt; action: ReceiptAction }) =>
      ipc.deliveryResolve(receipt.clientId, action),
    onSuccess: (result, { receipt }) => {
      if (result === "unknown") return;
      setConfirm(undefined);
      if (receipt.revision !== null) onSettled(receipt.revision);
      void client.invalidateQueries({ queryKey: ["draft"] });
      void client.invalidateQueries({ queryKey: queryKeys.draftTargets });
      void client.invalidateQueries({ queryKey: ["delivery-receipts"] });
      if (result === "goalFailed") useAppStore.getState().showToast(t("command.goalFailed"), "error");
      if (result === "delivered") useAppStore.getState().showToast(t("receipt.delivered"));
    },
    onError: () => { void client.invalidateQueries({ queryKey: ["delivery-receipts"] }); },
  });
  // One read per new ID. A missing rollout remains unknown, even when the
  // conversation contains a message with exactly the same text.
  const checked = useRef(new Set<string>());
  useEffect(() => {
    if (busy || archived || isPending) return;
    const receipt = data?.find((r) => !checked.current.has(r.clientId));
    if (receipt) {
      checked.current.add(receipt.clientId);
      mutate({ receipt, action: "check" });
    }
  }, [archived, busy, data, isPending, mutate]);

  if (archived || !data?.length) return null;
  return (
    <div className="max-h-36 overflow-y-auto text-xs">
      {data.map((receipt) => {
        const retryable = receipt.revision !== null ||
          (receipt.queueId !== null && receipt.queueId === uncertain);
        return (
          <div className="flex flex-wrap items-center gap-1 rounded-lg bg-panel-2 px-2 py-1" key={receipt.clientId}>
            <span className="text-warning" title={receipt.clientId}>
              {t(retryable ? "receipt.unknown" : "receipt.expired")} · {receipt.clientId.slice(0, 8)}
            </span>
            {target.kind !== "session" && (
              <Button size="xs" variant="ghost" onClick={() =>
                selectThread(target.kind === "newProject" ? target.projectId : null, receipt.threadId)}>
                {t("directory.review")}
              </Button>
            )}
            <Button size="xs" variant="ghost" disabled={busy || isPending}
              onClick={() => mutate({ receipt, action: "check" })}>{t("receipt.check")}</Button>
            {retryable && (confirm === receipt.clientId ? <>
              <span className="text-warning">{t("receipt.duplicate")}</span>
              <Button size="xs" variant="danger" disabled={busy || isPending}
                onClick={() => mutate({ receipt, action: "retry" })}>{t("receipt.retryConfirm")}</Button>
              <Button size="xs" variant="ghost" onClick={() => setConfirm(undefined)}>{t("common.cancel")}</Button>
            </> : (
              <Button size="xs" variant="ghost" disabled={busy || isPending}
                onClick={() => setConfirm(receipt.clientId)}>{t("receipt.retry")}</Button>
            ))}
            <Button size="xs" variant="ghost" disabled={busy || isPending}
              title={t("receipt.cancelHint")}
              onClick={() => mutate({ receipt, action: "cancel" })}>{t("receipt.cancel")}</Button>
          </div>
        );
      })}
      {error && <span role="alert" className="text-danger">{errorMessage(error, t)}</span>}
    </div>
  );
}
