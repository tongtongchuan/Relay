import { useRef, useState } from "react";
import { useDeletionReview } from "./useDeletionReview";
import type { ThreadReplica } from "../stores/threadStore";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { SessionSummary } from "../lib/ipc";

type Operation = "archive" | "restore" | "delete";
// True means the local change committed and Codex sync is pending.
export type BatchAction = (operation: Operation, threadId: string) => Promise<boolean>;

interface BatchTarget {
  threadId: string;
  label: string;
}

export function useBatch(rows: SessionSummary[], perform: BatchAction, owner: (projectId: number | null) => string, replicas?: Record<string, ThreadReplica>) {
  const { t } = useI18n();
  const [selected, setSelected] = useState(new Set<string>());
  const [confirmation, setConfirmation] = useState<BatchTarget[] | null>(null);
  const [reports, setReports] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  // Freeze names with IDs at confirmation so a refresh or a successful
  // deletion cannot change which duplicate a later result refers to.
  const labelFor = ({ title, session }: SessionSummary) =>
    `${title || t("sidebar.untitled")} · ${owner(session.projectId)}`;
  const labels = new Map<string, number>();
  const targets: BatchTarget[] = [];
  if (selected.size) {
    for (const row of rows) {
      if (row.session.missing) continue;
      const label = labelFor(row);
      labels.set(label, (labels.get(label) ?? 0) + 1);
      if (selected.has(row.session.threadId)) targets.push({ threadId: row.session.threadId, label });
    }
    for (const target of targets) {
      if (labels.get(target.label)! > 1) target.label += ` · ${target.threadId}`;
    }
  }

  const review = useDeletionReview((confirmation ?? targets).map((row) => row.threadId),
    { confirmed: !!confirmation, replicas });

  const reset = () => {
    setSelected(new Set());
    setConfirmation(null);
    setReports([]);
  };
  const run = async (operation: Operation) => {
    if (running.current) return;
    const batch = operation === "delete" ? confirmation : targets;
    if (!batch?.length) return;
    running.current = true;
    setBusy(true);
    setConfirmation(null);
    setReports([]);
    const messages: string[] = [];
    const failed = new Set<string>();
    for (const { threadId, label } of batch) {
      try {
        if (await perform(operation, threadId)) messages.push(`${label} · ${t("sidebar.pendingSync")}`);
      } catch (error) {
        failed.add(threadId);
        messages.push(`${label} · ${errorMessage(error, t)}`);
      }
    }
    setReports([t("sidebar.batchResult", { count: batch.length - failed.size, total: batch.length }), ...messages]);
    setSelected(failed);
    setBusy(false);
    running.current = false;
  };
  const checkbox = (row: SessionSummary) => {
    const { session, title } = row;
    const description = `${labelFor(row)} · ${session.threadId}`;
    return (
      <input type="checkbox" className="mx-1 size-4 shrink-0 accent-accent"
        title={description} aria-description={description}
        aria-label={t("sidebar.selectThread", { title: title || t("sidebar.untitled") })}
        checked={selected.has(session.threadId)}
        disabled={busy || !!confirmation || session.missing}
        onChange={() => {
          const next = new Set(selected);
          if (!next.delete(session.threadId)) next.add(session.threadId);
          setSelected(next);
        }} />
    );
  };
  return { targets, checkbox, reports, busy, review, confirmation, setConfirmation, reset, run };
}
