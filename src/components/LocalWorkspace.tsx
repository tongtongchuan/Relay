import { useDeferredValue, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useI18n } from "../i18n";
import { targetKey } from "../lib/conversations";
import { errorMessage } from "../lib/errors";
import { SEARCH_PAGE_SIZE, type ConversationTarget } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { Button } from "./ui/Button";
import { CopyButton } from "./ui/CopyButton";
import { Modal } from "./ui/Modal";

// Only use SQLite readers. Normal thread open/find and sidebar synchronization
// may launch Codex or try to fill gaps in the local index.
export function LocalWorkspace({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const ipc = useIpc();
  const [filter, setFilter] = useState("");
  const query = useDeferredValue(filter.trim());
  const [offset, setOffset] = useState(0);
  const [target, setTarget] = useState<ConversationTarget | null>(null);
  const [thread, setThread] = useState<string | null>(null);
  const [start, setStart] = useState(0);
  const targets = useQuery({ queryKey: ["offline", "drafts"], queryFn: () => ipc.draftsListTargets() });
  const projects = useQuery({ queryKey: ["offline", "projects"], queryFn: () => ipc.projectsList() });
  const page = useQuery({
    queryKey: ["offline", "search", query, offset],
    queryFn: () => ipc.searchConversations({ query, offset, includeArchived: true, scope: null, category: "all" }),
  });
  const messages = useQuery({
    queryKey: ["offline", "messages", thread, start], enabled: !!thread, gcTime: 0,
    queryFn: () => ipc.localMessages(thread!, start),
  });
  const drafts = useQuery({
    queryKey: ["offline", "draft", target], enabled: !!target, gcTime: 0,
    queryFn: async () => {
      const [saved, held] = await Promise.all([ipc.draftsGet(target!), ipc.draftsHeld(target!)]);
      return saved ? [saved, ...held.filter((item) => item.revision !== saved.revision)] : held;
    },
  });
  const projectName = (id: number) => projects.data?.find((p) => p.id === id)?.displayName ?? "#" + id;
  const error = targets.error || projects.error || page.error || messages.error || drafts.error;
  const row = "block w-full truncate rounded-lg px-2 py-1.5 text-left text-sm hover:bg-panel-2 aria-pressed:bg-accent-soft";
  return (
    <Modal open title={t("offline.open")} description={t("offline.hint")} size="xl" onClose={onClose} closeLabel={t("common.close")}>
      <input type="search" autoFocus aria-label={t("search.title")} placeholder={t("search.placeholder")}
        className="mb-3 w-full rounded-lg border border-line bg-canvas px-3 py-2 text-sm" value={filter}
        onChange={(event) => { setFilter(event.target.value); setOffset(0); }} />
      {error && <p role="alert" className="text-sm text-danger">{errorMessage(error, t)}</p>}
      <div className="grid min-h-64 grid-cols-[minmax(10rem,2fr)_3fr] gap-4">
        <section className="max-h-[55vh] overflow-y-auto border-r border-line pr-2">
          {!!targets.data?.length && <h3 className="px-2 text-xs font-semibold text-muted">{t("sidebar.draft")}</h3>}
          {targets.data?.map((item) => (
            <button key={targetKey(item)} className={row} aria-pressed={!!target && targetKey(item) === targetKey(target)}
              onClick={() => { setThread(null); setTarget(item); }}>
              {item.kind === "session" ? item.threadId : item.kind === "newProject" ? projectName(item.projectId) : t("sidebar.independent")}
            </button>
          ))}
          <h3 className="mt-3 px-2 text-xs font-semibold text-muted">{t(query ? "search.matches" : "search.recent")}</h3>
          {page.isLoading && <p className="p-2 text-xs">{t("common.loading")}</p>}
          {page.data?.groups.map((group) => {
            const excerpt = group.first?.excerpt;
            if (!group.threadId) return <p key={group.projectId} className="p-2 text-xs">{group.title}</p>;
            return <button key={group.threadId} className={row} aria-pressed={thread === group.threadId}
              onClick={() => { setTarget(null); setThread(group.threadId); setStart(0); }}>
              {group.title || group.threadId}
              {excerpt && <span className="block truncate text-xs text-muted">{excerpt.before}<mark>{excerpt.text}</mark>{excerpt.after}</span>}
            </button>;
          })}
          {page.data?.groups.length === 0 && <p className="p-2 text-xs text-muted">{t("search.none")}</p>}
          <Pages offset={offset} next={!!page.data?.hasMore} onChange={setOffset} />
        </section>
        <section className="max-h-[55vh] space-y-3 overflow-y-auto">
          {!thread && !target && <p className="text-sm text-muted">{t("offline.pick")}</p>}
          {target && drafts.data?.map(({ revision, input }) => {
            const text = [input.text, ...input.attachments.map((a) => a.path),
              ...(input.references ?? []).map((ref) => ref.text)].filter(Boolean).join("\n\n");
            return <article key={revision} className="rounded-lg border border-line p-3">
              <CopyButton text={text} label={t("offline.copy")} />
              <p className="text-sm whitespace-pre-wrap wrap-anywhere">{text}</p>
            </article>;
          })}
          {(messages.isLoading || drafts.isLoading) && <p>{t("common.loading")}</p>}
          {thread && messages.data?.map((text, index) => (
            <p key={start + index} className="border-b border-line pb-3 text-sm whitespace-pre-wrap wrap-anywhere">{text}</p>
          ))}
          {thread && !messages.isLoading && !messages.data?.length && <p className="text-sm text-muted">{t("offline.noIndex")}</p>}
          {thread && <Pages offset={start} next={messages.data?.length === SEARCH_PAGE_SIZE} onChange={setStart} />}
        </section>
      </div>
    </Modal>
  );
}

function Pages({ offset, next, onChange }: { offset: number; next: boolean; onChange: (value: number) => void }) {
  const { t } = useI18n();
  if (!offset && !next) return null;
  return <div className="mt-2 flex flex-wrap gap-2">
    <Button size="xs" disabled={!offset} onClick={() => onChange(offset - SEARCH_PAGE_SIZE)}>{t("search.prevPage")}</Button>
    <Button size="xs" disabled={!next} onClick={() => onChange(offset + SEARCH_PAGE_SIZE)}>{t("search.nextPage")}</Button>
  </div>;
}
