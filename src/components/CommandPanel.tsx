import { useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { useI18n } from "../i18n";
import type { ContextUsage, ConversationTarget, Inspection } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { errorMessage } from "../lib/errors";
import { useThreadStore } from "../stores/threadStore";
import { Modal } from "./ui/Modal";

export type Panel = Inspection | "goal" | "model" | "permissions";

export function CommandPanel({ panel, target, goal, children, onSelect, onClose }: {
  panel: Panel;
  target: ConversationTarget;
  goal?: string;
  children?: ReactNode;
  onSelect: (skill: string) => void;
  onClose: () => void;
}) {
  const { t } = useI18n();
  const ipc = useIpc();
  const [search, setSearch] = useState("");
  const query = panel === "skills" || panel === "status" || panel === "mcp" ? panel : null;
  const result = useQuery({
    queryKey: ["inspect", target, query], enabled: !!query,
    queryFn: () => ipc.composerInspect(target, query!),
    gcTime: 0, retry: false, refetchOnWindowFocus: false,
  });
  const data = result.data;
  // The open thread keeps receiving usage while the quota request runs.
  // A null update (e.g. compaction) must also replace an older result.
  const usage = useThreadStore((state) => panel === "status" && target.kind === "session"
    ? state.threads[target.threadId]?.snapshot.contextUsage : undefined);
  const context = usage === undefined && data?.kind === "status" ? data.context : usage;
  const rows = data?.kind === "skills" ? data.skills.filter((skill) =>
    (skill.name + " " + skill.description).toLowerCase().includes(search.toLowerCase())) : [];
  return (
    <Modal open onClose={onClose} closeLabel={t("common.close")} title={"/" + panel}>
      <div className="space-y-3 text-sm wrap-anywhere">
        {children}
        {panel === "goal" && <>
          <p className="whitespace-pre-wrap">{goal ?? t("command.noGoal")}</p>
          <p className="text-xs text-muted">{t("command.goalHelp")}</p>
        </>}
        {result.isFetching && <p role="status">{t("common.loading")}</p>}
        {result.error && <p role="alert">{errorMessage(result.error, t)}</p>}
        {data?.kind === "skills" && <>
          <input autoFocus value={search} onChange={(event) => setSearch(event.target.value)}
            aria-label={t("command.skills")} placeholder={t("command.skills")}
            className="w-full rounded-lg border border-line bg-canvas px-3 py-2" />
          {!rows.length && <p>{t("command.empty")}</p>}
          {rows.map(({ name, description }, i) =>
            <button key={name + i} onClick={() => onSelect(name)}
              className="block w-full rounded-lg px-3 py-2 text-left hover:bg-panel-2">
              <span className="font-mono text-accent">${name}</span>
              <span className="block text-xs text-muted">{description}</span>
            </button>)}
        </>}
        {data?.kind === "mcp" && <>
          {!data.servers.length && <p>{t("command.empty")}</p>}
          {data.servers.map(({ name, auth, status, tools, error }, i) =>
            <section key={name + i} className="rounded-lg border border-line p-3">
              <strong>{name}</strong>
              <div className="text-xs text-muted">{[status, auth].filter(Boolean).join(" · ")}</div>
              {error && <p className="text-danger">{error}</p>}
              {!!tools.length && <details><summary className="cursor-pointer">{t("command.tools")} ({tools.length})</summary>
                <p className="font-mono text-xs">{tools.join(" · ")}</p></details>}
            </section>)}
        </>}
        {panel === "status" && target.kind === "session" && <p className="font-mono text-xs">{target.threadId}</p>}
        {panel === "status" && context !== undefined && (context
          ? <ContextDetails usage={context} />
          : <p className="text-muted">{t(target.kind === "session" ? "command.contextMissing" : "command.contextDraft")}</p>)}
        {data?.kind === "status" && <>
          {data.windows.map((window, index) =>
            <p key={index}>{t("command.remaining")} {Math.max(0, 100 - window.usedPercent)}%
              {window.windowDurationMins != null && " · " + t("command.period", { minutes: window.windowDurationMins })}
              {window.resetsAt != null && <span className="block text-xs text-muted">
                {t("command.reset")} {new Date(window.resetsAt * 1000).toLocaleString()}</span>}
            </p>)}
          {data.error && <p className="text-muted">{data.error}</p>}
        </>}
      </div>
    </Modal>
  );
}

function ContextDetails({ usage }: { usage: ContextUsage }) {
  const { t, locale } = useI18n();
  const { used, capacity, source } = usage;
  const hasCapacity = capacity != null && capacity > 0;
  const percent = hasCapacity
    ? (used / capacity).toLocaleString(locale, { style: "percent", maximumSignificantDigits: 3 })
    : null;
  return (
    <section aria-live="polite">
      <p>{t("command.context")} · {t(source === "live" ? "command.contextLive" : "command.contextHistory")}</p>
      <p className="tabular-nums">
        {used.toLocaleString(locale)}
        {hasCapacity && " / " + capacity.toLocaleString(locale)}
        {" " + t("command.tokens") + " · " + (percent ?? t("command.contextCapacityMissing"))}
      </p>
    </section>
  );
}
