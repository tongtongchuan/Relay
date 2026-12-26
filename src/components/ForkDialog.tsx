import { useState } from "react";

import { useI18n } from "../i18n";
import { errorMessage, normalizeError } from "../lib/errors";
import type { ForkBoundary, ForkPoint, ThreadSnapshot, TimelineItem } from "../lib/ipc";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

export interface ForkSelection {
  item: TimelineItem;
  mode: "beforeInput" | "throughReply" | "middle";
}

export function ForkDialog({ selection, sharedFolder, activeGoal, blocked, onFork, onRefreshHistory, onClose }: {
  selection: ForkSelection;
  sharedFolder?: boolean;
  activeGoal?: boolean;
  blocked?: boolean;
  onFork: (point: ForkPoint) => Promise<ThreadSnapshot>;
  onRefreshHistory?: () => Promise<ThreadSnapshot>;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const { item, mode } = selection;
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<{ message: string; action: "retry" | "refresh" | "close" }>();
  const refresh = failure?.action === "refresh";
  const choices: ForkBoundary[] = mode === "middle" ? ["beforeTurn", "throughTurn"] : [mode];

  const run = async (operation: () => Promise<ThreadSnapshot>) => {
    if (pending || blocked) return;
    setPending(true);
    try {
      await operation();
      onClose();
    } catch (error) {
      const { code } = normalizeError(error);
      setFailure({
        message: errorMessage(error, t),
        action: refresh || code === "fork.position" ? "refresh"
          : ["fork.created", "fork.unverified", "fork.uncertain"].includes(code) ? "close" : "retry",
      });
    } finally {
      setPending(false);
    }
  };

  const submit = (boundary: ForkBoundary) => {
    const { turnId, id: itemId } = item;
    if (turnId) void run(() => onFork({ position: { turnId, itemId }, boundary }));
  };

  return (
    <Modal
      open
      size="sm"
      title={t(`fork.${mode}`)}
      closeLabel={t("common.cancel")}
      onClose={pending ? undefined : onClose}
      footer={
        <div className="flex flex-wrap justify-end gap-2">
          <Button size="sm" variant="ghost" disabled={pending} onClick={onClose}>
            {t(failure?.action === "close" ? "common.close" : "common.cancel")}
          </Button>
          {refresh && onRefreshHistory && (
            <Button size="sm" variant="primary" disabled={pending || blocked} onClick={() => void run(onRefreshHistory)}>
              {t("thread.refreshHistory")}
            </Button>
          )}
          {(!failure || failure.action === "retry") && choices.map((choice) => (
            <Button
              key={choice}
              size="sm"
              variant={mode === "middle" ? "secondary" : "primary"}
              disabled={pending || blocked}
              onClick={() => submit(choice)}
            >
              {t(mode === "middle" ? `fork.${choice}` : "thread.fork")}
            </Button>
          ))}
        </div>
      }
    >
      <div className="space-y-3 text-sm text-ink-soft">
        <p>{t(`fork.${mode}Body`)}</p>
        <div className="max-h-32 overflow-auto whitespace-pre-wrap rounded-lg bg-rail px-3 py-2 text-xs break-words">
          {(item.kind.type === "userMessage" || item.kind.type === "assistantMessage") && item.kind.text}
          {item.kind.type === "userMessage" && item.kind.attachments.map((file) => (
            <div key={file.id}>{file.name || file.path.split(/[\\/]/).pop()}</div>
          ))}
        </div>
        {activeGoal && <p className="text-xs">{t("fork.activeGoal")}</p>}
        {sharedFolder && <p className="text-xs">{t("directory.forkShared")}</p>}
        {pending && <p role="status">{t(refresh ? "common.loading" : "fork.verifying")}</p>}
        {!pending && (blocked || failure) && (
          <p role="alert" className="text-xs break-words text-danger">{failure?.message ?? t("fork.busy")}</p>
        )}
      </div>
    </Modal>
  );
}
