import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, ArrowUpRight, Pencil, Quote, X } from "lucide-react";

import { useMessageSelection } from "../hooks/useMessageSelection";
import { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { withoutSentReferences } from "../lib/referenceBlocks";
import { MAX_INPUT_CHARS, REFERENCE_LANGUAGE, type DraftInput, type ReferenceSnapshot, type RelayIpc, type SearchHit, type TimelineItem } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { cacheSession, useProjectsQuery } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { positionIndex } from "../stores/reading";
import { ConversationPicker } from "./ConversationSearch";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

function count(text: string) {
  // Count Unicode scalars without allocating an array for an entire thread.
  return text.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]/g, " ").length;
}

function useReferenceLabel() {
  const { t } = useI18n();
  return (row: ReferenceSnapshot) => [
    row.projectName ?? t("sidebar.independent"), row.title || t("thread.untitled"),
    t("reference." + row.author), row.selection && t("reference.excerpt"),
  ].filter(Boolean).join(" · ");
}

// All source links in the window compete for the same navigation. Keep
// separate windows and independent IPC providers isolated.
const latestSource = new WeakMap<RelayIpc, symbol>();

function sourceJump(row: ReferenceSnapshot, item: TimelineItem) {
  if (!row.selection || row.compactStart == null) return row.position;
  const { anchor, focus } = row.selection;
  let attachment = row.attachmentSpans?.find(({ start, end }) => start <= anchor && focus <= end);
  // A legacy attachment-only snapshot may predate the picker offset map.
  if (!row.attachmentSpans && item.kind.type === "userMessage" && !item.kind.text) {
    let start = 0;
    for (const [index, file] of item.kind.attachments.entries()) {
      const name = file.name || file.path.split(/[\\/]/).pop() || "";
      const end = start + name.length;
      if (start <= anchor && focus <= end && name.slice(anchor - start, focus - start) === row.text) {
        attachment = { start, end, index };
        break;
      }
      start = end + 1;
    }
  }
  const offset = attachment?.start ?? 0;
  return {
    ...row.position, fromReference: true, includeReferenceBlocks: row.includeReferenceBlocks,
    compactStart: row.compactStart,
    start: anchor - offset, end: focus - offset, attachmentIndex: attachment?.index ?? null,
    excerpt: { before: "", text: row.text, after: "" },
  };
}

function SourceButton({ row, showLabel }: { row: ReferenceSnapshot; showLabel?: boolean }) {
  const { t } = useI18n();
  const label = useReferenceLabel();
  const { ipc, navigate } = useThreadActions();
  const client = useQueryClient();
  const [missing, setMissing] = useState<ReferenceSnapshot>();
  const [opening, setOpening] = useState<ReferenceSnapshot>();
  const current = useRef<symbol | null>(null);
  useEffect(() => () => { current.current = null; }, [row]);
  // Checking registration never resumes the source or marks it read.
  const session = useQuery({
    queryKey: ["search", "reference-source", row.threadId],
    queryFn: () => ipc.sessionsGet(row.threadId),
    retry: false, gcTime: 0,
  });
  const unavailable = missing === row || session.isError || session.data?.missing;
  async function open() {
    const revision = useAppStore.getState().navigationRevision;
    const request = Symbol();
    current.current = request;
    latestSource.set(ipc, request);
    const valid = () => request === current.current && latestSource.get(ipc) === request &&
      revision === useAppStore.getState().navigationRevision;
    setOpening(row);
    try {
      const { items } = await ipc.threadHistory(row.threadId);
      if (!valid()) return;
      const item = items[positionIndex(items, row.position)];
      if (!item) throw new Error();
      const source = await ipc.sessionsGet(row.threadId);
      if (!valid()) return;
      if (source.missing || source.threadId !== row.threadId) throw new Error();
      const jump = sourceJump(row, item);
      setMissing(undefined);
      cacheSession(client, source);
      navigate({ kind: source.archivedAt == null ? "session" : "archived",
        projectId: source.projectId, threadId: source.threadId, jump });
    } catch {
      if (valid()) setMissing(row);
    } finally {
      if (request === current.current) setOpening(undefined);
    }
  }

  return <Button size="xs" variant="ghost" className="max-w-full text-accent-ink" disabled={opening === row}
    title={t("reference.open")} onClick={() => void open()}>
    <span className="truncate">{showLabel ? label(row) : t("reference.open")}</span>
    {unavailable && <span role="status" className="text-warning">{t("reference.missing")}</span>}
    <ArrowUpRight className="size-3.5 shrink-0" aria-hidden />
  </Button>;
}

function useSentSources(threadId: string, clientId: string | undefined, text: string) {
  const ipc = useIpc();
  return useQuery({
    queryKey: ["reference-links", threadId, clientId, text],
    queryFn: () => ipc.referenceLinks(threadId, clientId!, text),
    enabled: !!clientId && text.includes(REFERENCE_LANGUAGE),
    retry: false, staleTime: Infinity, gcTime: 0,
  });
}

export function CopyToDraft({ threadId, message, onCopy }: {
  threadId: string;
  message: Extract<TimelineItem["kind"], { type: "userMessage" }>;
  onCopy: (input: DraftInput) => void;
}) {
  const { t } = useI18n();
  const links = useSentSources(threadId, message.clientId, message.text);
  function copy() {
    const references = links.data ?? [];
    const text = withoutSentReferences(message.text, references.length);
    const attachments = message.attachments
      .filter((file) => file.path && !/^(data:|blob:|[a-z]+:\/\/)/i.test(file.path))
      .map((file) => ({ ...file, id: crypto.randomUUID() }));
    if (attachments.length < message.attachments.length) {
      useAppStore.getState().showToast(t("reference.mediaUnavailable"));
    }
    if (text == null) onCopy({ text: message.text, attachments });
    else if (text || attachments.length || references.length) onCopy({ text, attachments, references });
  }
  return <Button size="xs" variant="ghost" icon={Pencil} disabled={links.isFetching} onClick={copy}>
    {t("reference.toDraft")}
  </Button>;
}

export function SentSources({ threadId, clientId, text }: { threadId: string; clientId: string; text: string }) {
  const links = useSentSources(threadId, clientId, text);
  return links.data?.map((row, index) => <SourceButton key={index} row={row} showLabel />);
}

interface PreviewProps {
  input: DraftInput;
  onClose: () => void;
}

export function ReferencePreview({ input, onClose }: PreviewProps) {
  const { t } = useI18n();
  const ipc = useIpc();
  const preview = useQuery({
    queryKey: ["reference-preview", input],
    queryFn: () => ipc.referencePreview(input),
    staleTime: Infinity, gcTime: 0, retry: false,
  });
  const length = count(preview.data ?? "");
  return <Modal open size="lg" title={t("reference.preview")} closeLabel={t("common.close")} onClose={onClose}>
    {preview.isPending ? <p role="status">{t("common.loading")}</p>
      : preview.isError ? <Button onClick={() => void preview.refetch()}>{t("common.retry")}</Button>
      : <>
        <p className="mb-3 text-xs text-muted">{t("reference.count", { count: input.references?.length ?? 0, length })}</p>
        {length > MAX_INPUT_CHARS && <p role="alert" className="text-sm text-warning">{t("reference.tooLong")}</p>}
        <pre className="whitespace-pre-wrap break-words rounded-lg bg-panel-2 p-4 font-sans text-sm leading-relaxed">{preview.data}</pre>
      </>}
  </Modal>;
}

export function ReferenceCards({ references, target, onPreview, onRemove, disabled }: {
  references: ReferenceSnapshot[]; target: string; onPreview: () => void; onRemove: (index: number) => void; disabled: boolean;
}) {
  const { t } = useI18n();
  const label = useReferenceLabel();
  return <div className="pt-2.5 text-xs">
    <div className="flex items-center justify-between gap-2 text-muted">
      <span className="truncate">{t("reference.target", { name: target })}</span>
      <Button size="xs" variant="ghost" onClick={onPreview}>{t("reference.preview")} ({references.length})</Button>
    </div>
    <div className="max-h-[18vh] space-y-1 overflow-y-auto">
      {references.map((row, index) => (
        <div key={index} className="flex items-center gap-1 rounded-lg border-l-2 border-accent bg-panel-2 px-2 py-1">
          <button type="button" className="min-w-0 flex-1 text-left" onClick={onPreview}>
            <span className="block truncate font-medium" title={label(row)}>{label(row)}</span>
            <span className="block truncate text-ink-soft">{row.text}</span>
          </button>
          <SourceButton row={row} />
          <Button size="icon-sm" variant="ghost" aria-label={t("reference.remove")} disabled={disabled} onClick={() => onRemove(index)}>
            <X aria-hidden className="size-3.5" />
          </Button>
        </div>
      ))}
    </div>
  </div>;
}

interface PickerProps {
  target: string;
  onClose: () => void;
  onAdd: (rows: ReferenceSnapshot[]) => void;
}

function SelectMessages({ rows, hit, onAdd }: {
  rows: ReferenceSnapshot[]; hit?: SearchHit; onAdd: PickerProps["onAdd"];
}) {
  const { t } = useI18n();
  const [checked, setChecked] = useState(new Map<number, ReferenceSnapshot>());
  const container = useRef<HTMLDivElement>(null);
  const selection = useMessageSelection(container);
  const selected = rows.flatMap((_, index) => checked.get(index) ?? []);
  const length = selected.reduce((sum, row) => sum + count(row.text), 0);
  const all = rows.length === selected.length && selected.every((r) => !r.selection);
  const match = hit && rows.findIndex((r) => r.position.turnId === hit.turnId && r.position.itemId === hit.itemId);
  useEffect(() => {
    container.current?.querySelector("[data-match]")?.scrollIntoView?.({ block: "center" });
  }, [match]);
  function check(index: number, value?: ReferenceSnapshot) {
    const next = new Map(checked);
    if (value) next.set(index, value);
    else next.delete(index);
    setChecked(next);
  }
  if (!rows.length) return <p className="text-sm text-muted">{t("reference.empty")}</p>;
  return <>
    <div className="my-2 flex items-center justify-between gap-2 text-xs text-muted">
      <span className="truncate">{rows[0].projectName ?? t("sidebar.independent")} · {rows[0].title || t("thread.untitled")}</span>
      <Button size="xs" variant="subtle" onClick={() => setChecked(all ? new Map() : new Map(rows.map((r, i) => [i, r])))}>
        {t(all ? "reference.clear" : "reference.all")}
      </Button>
    </div>
    <p className="mb-2 text-xs text-muted">{t("reference.hint")}</p>
    <div className="max-h-[45vh] divide-y divide-line overflow-y-auto overscroll-contain" ref={container}>
      {rows.map((row, index) => {
        const picked = checked.get(index);
        const excerpt = selection?.id === String(index) ? selection.excerpt : undefined;
        return <div key={index} data-quote-id={index} data-match={match === index || undefined}
          className="relative space-y-1 px-2 py-3 text-sm data-[match]:bg-accent-soft">
          <div className="flex items-center justify-between gap-2">
            <label className="flex items-center gap-2 font-medium">
              <input type="checkbox" checked={!!picked} onChange={(e) => check(index, e.target.checked ? row : undefined)} />
              {t("reference." + row.author)} · {index + 1}
              {match === index && <span className="rounded border border-current px-1.5 text-xs">
                {t("reference.match")}
              </span>}
            </label>
            {excerpt && <Button variant="subtle" size="xs" icon={Quote}
              className={selection?.placement ? "absolute z-10 shadow-sm" : undefined} style={selection?.placement}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => { check(index, { ...row, ...excerpt }); window.getSelection()?.removeAllRanges(); }}>
              {t("reference.selection")}
            </Button>}
            {picked?.selection && !excerpt && <Button variant="ghost" size="xs" onClick={() => check(index, row)}>{t("reference.whole")}</Button>}
          </div>
          <div data-quote-body className="select-text whitespace-pre-wrap break-words pl-5 leading-relaxed text-ink-soft">
            {picked?.selection ? <>{row.text.slice(0, picked.selection.anchor)}<mark>{picked.text}</mark>{row.text.slice(picked.selection.focus)}</> : row.text}
          </div>
        </div>;
      })}
    </div>
    {length > MAX_INPUT_CHARS && <p role="alert" className="text-sm text-warning">{t("reference.tooLong")}</p>}
    <div className="mt-3 flex items-center justify-between border-t border-line pt-3 text-xs text-muted">
      <span role="status">{t("reference.count", { count: selected.length, length })}</span>
      <Button size="sm" variant="primary" icon={Quote} disabled={!selected.length || length > MAX_INPUT_CHARS}
        onClick={() => onAdd(selected)}>{t("reference.add")}</Button>
    </div>
  </>;
}

export function ReferencePicker({ target, onAdd, onClose }: PickerProps) {
  const { t } = useI18n();
  const ipc = useIpc();
  const projects = useProjectsQuery();
  const [source, setSource] = useState<{ threadId: string; hit?: SearchHit }>();
  const messages = useQuery({
    queryKey: ["reference-messages", source?.threadId],
    queryFn: () => ipc.referenceMessages(source!.threadId),
    enabled: !!source, gcTime: 0, staleTime: Infinity, retry: false,
  });
  return <Modal open size="lg" title={t("reference.pick")} description={t("reference.target", { name: target })}
    onClose={onClose} closeLabel={t("common.close")}>
    {!source ? <ConversationPicker pickThread projects={projects.data ?? []}
      onSelect={({ threadId }, hit) => { if (threadId) setSource({ threadId, hit }); }} />
      : <>
        <Button size="xs" variant="ghost" icon={ArrowLeft} onClick={() => setSource(undefined)}>{t("search.title")}</Button>
        {messages.isPending ? <p role="status">{t("common.loading")}</p>
          : messages.isError ? <p role="alert" className="text-sm text-warning">{t("reference.missing")}
            <Button size="xs" onClick={() => void messages.refetch()}>{t("common.retry")}</Button></p>
          : <SelectMessages rows={messages.data} hit={source.hit} onAdd={onAdd} />}
      </>}
  </Modal>;
}
