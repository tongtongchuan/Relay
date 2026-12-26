import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, Folder, MessageSquare, Search } from "lucide-react";
import { useSettledQuery, useThreadMatches } from "../hooks/useSearch";
import { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { sessionScope } from "../lib/conversations";
import { trimSearch } from "../lib/highlight";
import { FIND_PAGE_SIZE, SEARCH_PAGE_SIZE } from "../lib/ipc";
import type { Project, SearchAction, SearchExcerpt, SearchGroup, SearchHit, SearchRequest } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { cacheSession } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";

function Excerpt({ value }: { value: SearchExcerpt }) {
  return <>{value.before}<mark>{value.text}</mark>{value.after}</>;
}

type SelectResult = (group: SearchGroup, hit?: SearchHit) => void;

function ResultGroup({ group, query, owner, onSelect }: {
  group: SearchGroup; query: string; owner: string; onSelect: SelectResult;
}) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const [offset, setOffset] = useState(0);
  const matches = useThreadMatches(expanded ? group.threadId ?? undefined : undefined, query, offset);
  const { title, titleMatch, first } = group;
  const Icon = group.threadId ? MessageSquare : Folder;
  const label = title || t("thread.untitled");
  return (
    <div className="rounded-lg border border-transparent focus-within:border-accent hover:bg-panel-2">
      <div className="flex items-center gap-1 pr-2">
        <button data-result type="button" className="flex min-w-0 flex-1 items-start gap-3 rounded-lg p-3 text-left focus:bg-accent-soft"
          onClick={() => onSelect(group, titleMatch ? undefined : first ?? undefined)}>
          <Icon className="mt-0.5 size-4 shrink-0 text-muted" aria-hidden />
          <span className="min-w-0 flex-1">
            <span className="flex items-center gap-2 text-sm">
              <span className="truncate font-medium">{titleMatch ? <Excerpt value={titleMatch} /> : label}</span>
              <span className="ml-auto max-w-[40%] truncate text-xs text-muted">{owner}</span>
              {group.archived && <span className="shrink-0 rounded bg-panel-3 px-1.5 text-xs">{t("sidebar.archived")}</span>}
            </span>
            {!expanded && first && !titleMatch && (
              <span className="mt-1 line-clamp-2 break-words text-[13px] text-ink-soft"><Excerpt value={first.excerpt} /></span>
            )}
          </span>
        </button>
        {first && (titleMatch || group.moreHits) && (
          <Button size="xs" variant="ghost" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            {t("search.matches")}<ChevronDown aria-hidden className={expanded ? "size-3 rotate-180" : "size-3"} />
          </Button>
        )}
      </div>
      {expanded && <div className="ml-8 border-l border-line pl-2">
        {matches.isPending ? <p role="status" className="p-2 text-xs">{t("common.loading")}</p>
          : matches.isError ? <Button size="sm" onClick={() => void matches.refetch()}>{t("common.retry")}</Button>
          : <>
            {matches.data.hits.map((hit, index) => (
              <button type="button" data-result key={index}
                className="block w-full rounded-lg p-2 text-left text-[13px] break-words hover:bg-panel-3 focus:bg-accent-soft"
                onClick={() => onSelect(group, hit)}>
                <Excerpt value={hit.excerpt} />
              </button>
            ))}
            <Paging offset={offset} more={offset + matches.data.hits.length < matches.data.total}
              step={FIND_PAGE_SIZE} change={setOffset} />
          </>}
      </div>}
    </div>
  );
}

function Paging({ offset, more, step, change }: {
  offset: number; more: boolean; step: number; change: (next: number) => void;
}) {
  const { t } = useI18n();
  if (!more && !offset) return null;
  return <div className="flex justify-center gap-2 py-2">
    <Button size="xs" disabled={!offset} onClick={() => change(offset - step)}>{t("search.prevPage")}</Button>
    <Button size="xs" disabled={!more} onClick={() => change(offset + step)}>{t("search.nextPage")}</Button>
  </div>;
}

// Previewing and expanding groups is deliberately independent of navigation.
export function ConversationPicker({ projects, onSelect, onRequestChange, pickThread }: {
  projects: Project[]; onSelect: SelectResult; onRequestChange?: () => void; pickThread?: boolean;
}) {
  const ipc = useIpc();
  const { t } = useI18n();
  const client = useQueryClient();
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [request, setRequest] = useState<SearchRequest>({
    query: "", category: "all", scope: null, includeArchived: false, offset: 0,
  });
  const update = (delta: Partial<SearchRequest>) => {
    onRequestChange?.();
    setRequest({ ...request, offset: 0, ...delta });
  };
  const ready = useSettledQuery(request.query);
  const results = useQuery({
    queryKey: ["search", "global", request],
    queryFn: () => ipc.searchConversations(request),
    enabled: ready,
    gcTime: 0,
    retry: false,
    refetchInterval: ({ state }) => state.data?.pending && !state.data.paused ? 800 : false,
  });
  const page = results.data;
  const query = trimSearch(request.query);
  const control = useMutation({
    mutationFn: (action: SearchAction) => ipc.searchIndex(action),
    onSuccess: () => client.invalidateQueries({ queryKey: ["search"] }),
  });
  const scope = request.scope;
  const keyboard = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    const rows = Array.from(list.current?.querySelectorAll<HTMLButtonElement>("[data-result]") ?? []);
    const index = rows.findIndex((row) => row === event.target);
    if (event.target !== input.current && index < 0) return;
    if (event.key === "Enter") {
      event.preventDefault();
      rows[Math.max(index, 0)]?.click();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = index + (event.key === "ArrowDown" ? 1 : -1);
      (index === -1 && next < 0 ? rows.at(-1) : rows[next] ?? input.current)?.focus();
    }
  };
  return (
    <div onKeyDown={keyboard}>
      <label className="flex items-center gap-2 rounded-lg border border-line bg-canvas px-3 focus-within:border-accent">
        <Search className="size-4 text-muted" aria-hidden />
        <input ref={input} data-autofocus type="text" aria-label={t("search.title")} placeholder={t("search.placeholder")}
          className="h-10 min-w-0 flex-1 bg-transparent text-sm outline-none" value={request.query}
          onChange={(event) => update({ query: event.target.value })} />
      </label>
      <div className="my-3 flex flex-wrap items-center gap-2">
        {(["all", "conversations", "projects", "messages"] as const).map((category) => (
          <Button key={category} size="xs" variant={category === request.category ? "subtle" : "ghost"}
            aria-pressed={category === request.category} onClick={() => update({ category })}>{t("search." + category)}</Button>
        ))}
        <select aria-label={t("sidebar.archiveScope")} className="ml-auto h-7 max-w-44 rounded-md border border-line bg-canvas px-2 text-xs"
          value={scope?.kind === "project" ? scope.projectId : scope ? "solo" : ""}
          onChange={({ target: { value } }) => update({ scope: value ? sessionScope(value === "solo" ? null : Number(value)) : null })}>
          <option value="">{t("search.everywhere")}</option>
          <option value="solo">{t("sidebar.independent")}</option>
          {projects.map((project) => <option value={project.id} key={project.id}>{project.displayName}</option>)}
        </select>
        <label className="flex items-center gap-1.5 text-xs">
          <input type="checkbox" checked={request.includeArchived} onChange={(event) => update({ includeArchived: event.target.checked })} />
          {t("search.archived")}
        </label>
      </div>
      <div className="flex min-h-7 flex-wrap items-center gap-2 text-xs text-muted" role="status">
        {results.isPending && t("common.loading")}
        {page?.paused ? t("search.paused") : page?.pending ? t("search.pending", { count: page.pending }) : null}
        {!!page?.failed && <>{t("search.partial", { count: page.failed })}
          <Button size="xs" disabled={control.isPending} onClick={() => control.mutate("retry")}>{t("common.retry")}</Button></>}
        {results.isError && <>{t("search.failed")} <Button size="xs" onClick={() => void results.refetch()}>{t("common.retry")}</Button></>}
        {control.isError && t("search.failed")}
      </div>
      <div ref={list} className="h-[min(40vh,26rem)] overflow-y-auto overscroll-contain" key={JSON.stringify(request)}>
        {!query && !!page?.groups.length && <p className="px-3 pb-1 text-xs text-muted">{t("search.recent")}</p>}
        {page && !page.groups.length && !page.pending && !page.failed && !page.paused &&
          <p className="py-12 text-center text-sm text-muted">{t(query ? "search.none" : "search.noRecent")}</p>}
        {page?.groups.map((group) => (
          <ResultGroup key={group.threadId ?? "project-" + group.projectId} group={group} query={query}
            owner={!group.threadId ? t("search.project") : group.projectId == null ? t("sidebar.independent")
              : projects.find((project) => project.id === group.projectId)?.displayName ?? ""}
            onSelect={pickThread && !group.threadId && group.projectId != null
              ? () => update({ scope: sessionScope(group.projectId), category: "conversations", query: "" })
              : onSelect} />
        ))}
        {page && <Paging offset={request.offset} step={SEARCH_PAGE_SIZE} more={page.hasMore} change={(offset) => update({ offset })} />}
      </div>
      <div className="mt-2 flex items-center gap-1 border-t border-line pt-2 text-xs text-muted">
        <span className="mr-auto">{t("search.keys")}</span>
        {page && <Button size="xs" variant="ghost" disabled={control.isPending}
          onClick={() => control.mutate(page.paused ? "resume" : "pause")}>{t(page.paused ? "search.resume" : "search.pause")}</Button>}
        <Button size="xs" variant="ghost" disabled={control.isPending} onClick={() => control.mutate("rebuild")}>{t("search.rebuild")}</Button>
      </div>
    </div>
  );
}

export function ConversationSearch({ projects }: { projects: Project[] }) {
  const { t } = useI18n();
  const actions = useThreadActions();
  const client = useQueryClient();
  const close = () => useAppStore.getState().setSearchOpen(false);
  const serial = useRef(0);
  useEffect(() => () => { serial.current++; }, []);
  const select: SelectResult = async (group, hit) => {
    const current = ++serial.current;
    const revision = useAppStore.getState().navigationRevision;
    const valid = () => current === serial.current && useAppStore.getState().searchOpen &&
      revision === useAppStore.getState().navigationRevision;
    if (!group.threadId) {
      useAppStore.getState().setFilterText("");
      if (group.projectId != null) actions.selectProject(group.projectId);
      close();
      return;
    }
    try {
      const session = await actions.ipc.sessionsGet(group.threadId);
      if (!valid()) return;
      if (session.missing || session.threadId !== group.threadId) throw new Error();
      cacheSession(client, session);
      useAppStore.getState().setFilterText("");
      actions.navigate({ kind: session.archivedAt == null ? "session" : "archived",
        projectId: session.projectId, threadId: session.threadId, jump: hit });
      close();
    } catch {
      if (valid()) {
        useAppStore.getState().showToast(t("timeline.positionMissing"), "error");
        void client.invalidateQueries({ queryKey: ["search"] });
      }
    }
  };
  return <Modal open title={t("search.title")} size="lg" closeLabel={t("common.close")} onClose={close}>
    <ConversationPicker projects={projects} onSelect={select} onRequestChange={() => { serial.current++; }} />
  </Modal>;
}
