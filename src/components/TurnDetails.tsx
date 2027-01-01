import { ChevronRight, FileDiff as DiffIcon } from "lucide-react";
import { useState } from "react";
import type { TurnDiff } from "../hooks/useTimelineRows";
import { useI18n } from "../i18n";
import { cn } from "../lib/cn";
import type { FileDiff, TurnBoundary } from "../lib/ipc";
import { FileDiffView } from "./FileDiffView";

const pad = (value: number) => String(value).padStart(2, "0");

function localTime(ms: number | null) {
  if (ms == null) return;
  const date = new Date(ms);
  if (!Number.isFinite(date.getTime())) return;
  const day = pad(date.getMonth() + 1) + "/" + pad(date.getDate());
  const time = pad(date.getHours()) + ":" + pad(date.getMinutes());
  return {
    short: (date.toDateString() === new Date().toDateString() ? "" : day + " ") + time,
    full: date.getFullYear() + "/" + day + " " + time + ":" + pad(date.getSeconds()),
  };
}

function duration(turn: TurnBoundary) {
  const ms = turn.durationMs ?? (turn.completedAtMs != null && turn.startedAtMs != null
    ? turn.completedAtMs - turn.startedAtMs : null);
  if (ms == null || ms < 0) return "";
  if (ms < 1000) return ms + "ms";
  const seconds = Math.round(ms / 1000);
  return (seconds < 60 ? "" : Math.floor(seconds / 60) + "m ") + (seconds % 60) + "s";
}

export function TurnWork({ turn, open, canFold, toggle }: {
  turn: TurnBoundary; open: boolean; canFold: boolean; toggle: (id: string) => void;
}) {
  const { t } = useI18n();
  const start = localTime(turn.startedAtMs);
  const end = localTime(turn.completedAtMs);
  const elapsed = duration(turn);
  const title = [
    start && t("timeline.startedAt", { time: start.full }),
    end && t("timeline.endedAt", { time: end.full }),
  ].filter(Boolean).join("\n");
  return <>
    {canFold && <button type="button" aria-expanded={open} title={title || undefined}
      aria-label={["Worked", elapsed, end?.short].filter(Boolean).join(" ")}
      className="flex items-center gap-2 py-2 text-[13px] text-muted tabular-nums hover:text-ink"
      onClick={() => toggle(turn.id)}>
      <ChevronRight aria-hidden className={cn("size-3.5 transition-transform", open && "rotate-90")} />
      <span>Worked {elapsed}</span>
      {end && <time className="ml-1.5">{end.short}</time>}
    </button>}
    {open && turn.resolved?.length ? (
      <ol aria-label={t("timeline.resolved.title")}
        className={cn("space-y-1 py-1.5 text-xs text-muted", turn.resolved.length > 1 && "list-decimal pl-5")}>
        {turn.resolved.map(({ category, outcome }, index) => (
          <li key={index}>
            {t("timeline.resolved." + category)} · {t("timeline.outcome." + outcome)}
          </li>
        ))}
      </ol>
    ) : null}
  </>;
}

function FileHistory({ files }: { files: FileDiff[] }) {
  const changes = new Map<string, FileDiff[]>();
  for (const file of files) {
    const records = changes.get(file.path);
    if (records) records.push(file);
    else changes.set(file.path, [file]);
  }
  return Array.from(changes, ([path, records]) =>
    <FileDiffView key={path} file={records} defaultOpen={changes.size === 1} />);
}

export function TurnDiffView({ diff }: { diff: TurnDiff }) {
  const [open, setOpen] = useState(false);
  return <div className="mt-2 border-t border-line">
    <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}
      className="flex w-full items-center gap-2 py-2 text-[13px] text-ink-soft hover:text-ink">
      <DiffIcon className="size-4" aria-hidden />Diff
      <ChevronRight aria-hidden className={cn("ml-auto size-3.5 transition-transform", open && "rotate-90")} />
    </button>
    {open && (diff.aggregate != null
      ? <pre className="max-h-96 overflow-auto rounded-lg bg-code-bg p-3 text-xs leading-relaxed text-ink-soft">
        {diff.aggregate.split("\n").map((line, i) =>
          <span key={i} className={cn("block", line.startsWith("+") && "text-[var(--diff-add-ink)]",
            line.startsWith("-") && "text-[var(--diff-del-ink)]")}>{line || " "}</span>)}
      </pre>
      : <FileHistory files={diff.files} />)}
  </div>;
}
