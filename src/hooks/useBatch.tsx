import { useRef, useState } from "react";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { SessionSummary } from "../lib/ipc";

type Operation = "archive" | "restore" | "delete";
// True means the local change committed and Codex sync is pending.
export type BatchAction = (operation: Operation, threadId: string) => Promise<boolean>;

export function useBatch(rows: SessionSummary[], perform: BatchAction) {
  const { t } = useI18n();
  const [selected, setSelected] = useState(new Set<string>());
  const [confirmation, setConfirmation] = useState<SessionSummary[] | null>(null);
  const [reports, setReports] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const targets = rows.filter(({ session }) => !session.missing && selected.has(session.threadId));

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
    for (const { session, title } of batch) {
      const name = title || t("sidebar.untitled");
      try {
        if (await perform(operation, session.threadId)) messages.push(`${name} · ${t("sidebar.pendingSync")}`);
      } catch (error) {
        failed.add(session.threadId);
        messages.push(`${name} · ${errorMessage(error, t)}`);
      }
    }
    setReports([t("sidebar.batchResult", { count: batch.length - failed.size, total: batch.length }), ...messages]);
    setSelected(failed);
    setBusy(false);
    running.current = false;
  };
  const checkbox = ({ session, title }: SessionSummary) => (
    <input type="checkbox" className="mx-1 size-4 shrink-0 accent-accent"
      aria-label={t("sidebar.selectThread", { title: title || t("sidebar.untitled") })}
      checked={selected.has(session.threadId)}
      disabled={busy || !!confirmation || session.missing}
      onChange={() => {
        const next = new Set(selected);
        if (!next.delete(session.threadId)) next.add(session.threadId);
        setSelected(next);
      }} />
  );
  return { targets, checkbox, reports, busy, confirmation, setConfirmation, reset, run };
}
