import { useContext, useState } from "react";
import { Archive, ArchiveRestore, FileDown, Trash2, X } from "lucide-react";

import { useI18n } from "../i18n";
import { useBatch, type BatchAction } from "../hooks/useBatch";
import { ThreadExportContext } from "../hooks/useThreadExport";
import type { Project, SessionSummary } from "../lib/ipc";
import { UnsentReview } from "./UnsentReview";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

export function BatchToolbar({ batch, onCancel }: {
  batch: ReturnType<typeof useBatch>;
  onCancel?: () => void;
}) {
  const { t } = useI18n();
  const { targets, busy, confirmation, setConfirmation, reports, run } = batch;
  const archived = !onCancel;
  const disabled = busy || !targets.length;
  return (
    <div className="w-full space-y-2 text-xs">
      {confirmation ? (
        <div className="space-y-2" role="alert">
          <p>{t("sidebar.confirmBatch")}</p>
          <UnsentReview review={batch.review} />
          <ul className="max-h-24 overflow-auto text-muted">
            {confirmation.map(({ threadId, label }) => (
              <li key={threadId} className="wrap-anywhere">{label}</li>
            ))}
          </ul>
          <div className="flex flex-wrap gap-2">
            <Button size="xs" autoFocus onClick={() => setConfirmation(null)}>{t("common.cancel")}</Button>
            <Button size="xs" variant="danger" disabled={batch.review.busy || batch.review.pending || !!batch.review.error} onClick={() => void run("delete")}>{t("sidebar.deleteThreadAction")}</Button>
          </div>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-1">
          <span className="mr-auto">{busy ? t("app.loading") : t("sidebar.selected", { count: targets.length })}</span>
          <Button size="xs" icon={archived ? ArchiveRestore : Archive} disabled={disabled}
            onClick={() => void run(archived ? "restore" : "archive")}>
            {t(archived ? "sidebar.menu.unarchive" : "sidebar.menu.archive")}
          </Button>
          <Button size="xs" variant="ghost" className="text-danger" icon={Trash2}
            disabled={disabled || batch.review.busy} title={batch.review.busy ? t("sidebar.archiveRunning") : undefined} onClick={() => setConfirmation(targets)}>{t("sidebar.menu.delete")}</Button>
          {onCancel && <Button size="icon-sm" variant="ghost" disabled={busy} aria-label={t("common.cancel")} onClick={onCancel}><X className="size-4" /></Button>}
        </div>
      )}
      <div role="status" className="max-h-28 overflow-auto wrap-anywhere empty:hidden">
        {reports.map((message, i) => <p key={i}>{message}</p>)}
      </div>
    </div>
  );
}

export function ArchiveModal({ rows, projects, onBatch, onClose, onPreview, onCleanup }: {
  rows: SessionSummary[];
  projects: Project[];
  onBatch: BatchAction;
  onClose: () => void;
  onPreview: (projectId: number | null, threadId: string) => void;
  onCleanup: (projectId: number | null, summary: SessionSummary) => void;
}) {
  const { t, locale } = useI18n();
  const threadExport = useContext(ThreadExportContext);
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState("all");
  const names = new Map(projects.map(({ id, displayName }) => [id, displayName]));
  const owner = (id: number | null) => id === null ? t("sidebar.independent") : names.get(id) ?? "";
  const search = query.trim().toLowerCase();
  const filtered = rows.filter(({ session, title }) =>
    (scope === "all" || String(session.projectId) === scope) &&
    (title.toLowerCase().includes(search) || owner(session.projectId).toLowerCase().includes(search)));
  const batch = useBatch(filtered, onBatch, owner);
  const locked = batch.busy || !!batch.confirmation;
  return (
    <Modal open={!threadExport?.open} size="lg" title={t("sidebar.archived")} closeLabel={t("common.close")}
      onClose={batch.busy ? undefined : onClose} footer={<BatchToolbar batch={batch} />}>
      <div className="sticky top-0 z-10 flex gap-2 bg-panel pb-3">
        <input type="search" disabled={locked} placeholder={t("sidebar.searchArchive")} aria-label={t("sidebar.searchArchive")}
          className="min-w-0 flex-1 rounded-lg border border-line bg-canvas px-3 py-2 text-sm"
          value={query} onChange={(event) => { setQuery(event.target.value); batch.reset(); }} />
        <select disabled={locked} className="max-w-1/2 rounded-lg border border-line bg-canvas px-2 text-sm"
          aria-label={t("sidebar.archiveScope")} value={scope}
          onChange={(event) => { setScope(event.target.value); batch.reset(); }}>
          <option value="all">{t("sidebar.allOwners")}</option>
          <option value="null">{t("sidebar.independent")}</option>
          {projects.map((project) => <option key={project.id} value={project.id}>{project.displayName}</option>)}
        </select>
      </div>
      {!filtered.length && <p className="py-10 text-center text-sm text-muted">{t(rows.length ? "sidebar.noMatches" : "sidebar.archiveEmpty")}</p>}
      {filtered.map((summary) => {
        const { session, title } = summary;
        const date = new Date(session.archivedAt!);
        return (
          <div key={session.threadId} className="flex items-center gap-2 rounded-lg px-1 hover:bg-panel-2">
            {batch.checkbox(summary)}
            <button type="button" disabled={locked || session.missing}
              className="flex min-w-0 flex-1 items-center gap-2 px-2 py-3 text-left"
              onClick={() => { onClose(); onPreview(session.projectId, session.threadId); }}>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-sm font-medium">{title || t("sidebar.untitled")}</span>
                <span className="block truncate text-xs text-muted">{owner(session.projectId)}</span>
              </span>
              {session.codexArchivePending && <span className="text-xs text-warning">{t("sidebar.pendingSync")}</span>}
              <time dateTime={date.toISOString()} className="text-xs text-muted">{date.toLocaleString(locale)}</time>
            </button>
            {!session.missing && threadExport && (
              <Button variant="ghost" size="icon-sm" disabled={locked}
                title={t("export.title")} aria-label={t("export.title")}
                aria-description={[title || t("sidebar.untitled"), owner(session.projectId), session.threadId].join(" · ")}
                onClick={() => threadExport.request({ threadId: session.threadId, title })}>
                <FileDown className="size-4" aria-hidden="true" />
              </Button>
            )}
            {session.missing && <Button size="xs" disabled={locked}
              onClick={() => { onClose(); onCleanup(session.projectId, summary); }}>{t("sidebar.menu.cleanup")}</Button>}
          </div>
        );
      })}
    </Modal>
  );
}
