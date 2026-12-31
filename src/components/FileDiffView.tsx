import { ChevronRight } from "lucide-react";
import { useMemo, useState } from "react";

import { cn } from "../lib/cn";
import { diffLines, diffStats } from "../lib/diff";
import { useI18n } from "../i18n";
import type { FileDiff } from "../lib/ipc";

function kindLabel(kind: string, t: (key: string) => string): string {
  const normalized = kind.toLowerCase();
  if (normalized === "add" || normalized === "create" || normalized === "added") {
    return t("timeline.kind.add");
  }
  if (normalized === "delete" || normalized === "remove" || normalized === "deleted") {
    return t("timeline.kind.delete");
  }
  if (normalized === "update" || normalized === "modify" || normalized === "modified") {
    return t("timeline.kind.update");
  }
  if (normalized === "move") return t("timeline.kind.move");
  return kind || t("timeline.status.unknown");
}

export function DiffStats({ files }: { files: FileDiff[] | FileDiff }) {
  const { added, removed } = useMemo(() => diffStats(files), [files]);
  if (added + removed === 0) return null;
  return (
    <span className="inline-flex shrink-0 gap-2 font-mono text-xs tabular-nums">
      <span className="min-w-5 text-right text-ink-soft">{added ? `+${added}` : ""}</span>
      <span className="min-w-5 text-right text-muted">{removed ? `−${removed}` : ""}</span>
    </span>
  );
}

export function FileDiffView({ file, defaultOpen = true }: { file: FileDiff | FileDiff[]; defaultOpen?: boolean }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(defaultOpen);
  const records = Array.isArray(file) ? file : [file];
  const first = records[0];
  if (!first) return null;
  const movePath = records.length === 1 ? first.movePath : undefined;

  return (
    <div>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-2.5 py-2 text-left text-ink-soft hover:text-ink"
      >
        <span title={movePath ? undefined : first.path}
          className={cn("min-w-0 flex-1 font-mono text-[12.5px]", movePath ? "whitespace-pre-wrap wrap-anywhere" : "truncate")}>
          <bdi>{first.path}</bdi>
          {movePath && <> → <bdi>{movePath}</bdi></>}
        </span>
        {records.length === 1 && <span className="text-xs text-muted">{kindLabel(first.kind, t)}</span>}
        <DiffStats files={file} />
        <ChevronRight className={cn("size-3.5 shrink-0 text-muted transition-transform", open && "rotate-90")} aria-hidden="true" />
      </button>
      {open && records.map((record, index) => (
        <div key={index}>
          {records.length > 1 && <div className="py-1 text-xs text-muted">
            {t("timeline.changeNumber", { index: index + 1 })} · {kindLabel(record.kind, t)}
            {record.movePath && <span className="font-mono whitespace-pre-wrap wrap-anywhere"> → <bdi>{record.movePath}</bdi></span>}
          </div>}
          <PatchBody diff={record.diff} />
        </div>
      ))}
    </div>
  );
}

function PatchBody({ diff }: { diff: string }) {
  const { t } = useI18n();
  const lines = useMemo(() => Array.from(diffLines(diff)), [diff]);
  return lines.length === 0 ? (
    <div className="px-4 pb-3 text-xs text-muted">{t("timeline.noDiff")}</div>
  ) : (
    <pre className="my-1 max-h-80 overflow-auto rounded-md bg-code-bg py-2 font-mono text-[12.5px] leading-[1.75]">
      <code className="block w-max min-w-full">
        {lines.map((line, index) => (
          <span
            key={index}
            className={cn(
              "block px-3 text-ink-soft",
              line.addition && "text-[var(--diff-add-ink)]",
              line.deletion && "text-[var(--diff-del-ink)]",
              line.hunk && "text-muted",
            )}
          >
            <span className="mr-3 inline-flex gap-2 text-right text-[11px] opacity-60 select-none" aria-hidden="true">
              <span className="w-8">{line.before}</span>
              <span className="w-8">{line.after}</span>
            </span>
            {line.text || " "}
          </span>
        ))}
      </code>
    </pre>
  );
}
