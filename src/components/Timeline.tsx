import { useContext, useMemo, useState, type ReactNode } from "react";
import {
  ArrowDown,
  ArrowUpRight,
  Bot,
  Brain,
  Check,
  ChevronRight,
  CircleHelp,
  FileDiff,
  GitFork,
  Image as ImageIcon,
  ListTodo,
  MessageSquare,
  Minimize2,
  Paperclip,
  Plug,
  Quote,
  Terminal,
  Wrench,
} from "lucide-react";

import { useTimelinePosition, type TimelineVisit } from "../hooks/useTimelinePosition";
import { requestKey } from "../hooks/usePendingAnswers";
import { useFind } from "../hooks/useSearch";
import { FindBar } from "./FindBar";
import { useI18n } from "../i18n";
import { REFERENCE_LANGUAGE } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { cn } from "../lib/cn";
import { agentDetails } from "../lib/subagents";
import { formatDuration, prettyJson, timestampToMs } from "../lib/format";
import type {
  Attachment,
  DraftInput,
  ForkPoint,
  ItemPosition,
  ReferenceSnapshot,
  PendingResponse,
  SearchHit,
  ThreadSnapshot,
  TimelineItem,
} from "../lib/ipc";
import { DiffStats, FileDiffView } from "./FileDiffView";
import { ForkDialog, type ForkSelection } from "./ForkDialog";
import { MarkdownText } from "./MarkdownText";
import { LocalImage } from "./LocalImage";
import { sessionTarget } from "../lib/conversations";
import { FileTarget, isImageAttachment, isLocalPath } from "../lib/localFiles";
import { PendingRequestCard } from "./PendingRequestCard";
import { messageText, useMessageSelection } from "../hooks/useMessageSelection";
import { TurnWork, TurnDiffView } from "./TurnDetails";
import { CopyToDraft, SentSources } from "./References";
import { Button } from "./ui/Button";
import { CopyButton } from "./ui/CopyButton";
import { Badge, type StatusTone } from "./ui/Status";

export interface TimelineProps {
  visit?: TimelineVisit;
  onCopyToDraft?: (message: DraftInput) => void;
  onReference?: (row: Omit<ReferenceSnapshot, "title" | "projectName" | "threadId">) => void;
  snapshot: Pick<ThreadSnapshot, "items" | "turns" | "pendingRequests" | "activeTurnId" | "goal"> &
    Partial<Pick<ThreadSnapshot, "parentThreadId" | "threadId">>;
  onFork?: (point: ForkPoint) => Promise<ThreadSnapshot>;
  onRefreshHistory?: () => Promise<ThreadSnapshot>;
  forkBusy?: boolean;
  sharedFolder?: boolean;
  onOpenSubagent?: (childThreadId: string) => void;
  onRespond?: (requestId: string, response: PendingResponse) => Promise<void>;
  onOpenUrl?: (url: string) => void;
}

const STATUS_KEYS: Record<string, string> = {
  inProgress: "timeline.status.inProgress",
  completed: "timeline.status.completed",
  failed: "timeline.status.failed",
  declined: "timeline.status.declined",
};

function statusMeta(status: string, t: (key: string) => string): { label: string; tone: StatusTone } {
  const normalized = status || "unknown";
  const key = STATUS_KEYS[normalized];
  const tone: StatusTone =
    normalized === "completed"
      ? "success"
      : normalized === "failed" || normalized === "declined"
        ? "danger"
        : normalized === "inProgress"
          ? "warning"
          : "neutral";
  return { label: key ? t(key) : normalized, tone };
}

function CollapsibleCard({
  icon: Icon,
  variant = "default",
  title,
  subtitle,
  meta,
  actions,
  defaultOpen = false,
  keepMounted = false,
  reveal,
  children,
  testId,
}: {
  icon: typeof Terminal;
  variant?: "default" | "files" | "command";
  title: string;
  subtitle?: string;
  meta?: ReactNode;
  actions?: ReactNode;
  defaultOpen?: boolean;
  keepMounted?: boolean;
  reveal?: ItemPosition;
  children: ReactNode;
  testId?: string;
}) {
  const [open, setOpen] = useState(defaultOpen);
  const [revealed, setRevealed] = useState<ItemPosition>();
  if (reveal !== revealed) {
    setRevealed(reveal);
    if (reveal) setOpen(true);
  }
  const files = variant === "files";
  return (
    <div data-testid={testId}>
      <div className="flex items-center gap-2">
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen((value) => !value)}
          className="flex min-w-0 flex-1 items-center gap-2.5 py-2 text-left text-[13px] text-ink-soft transition-colors hover:text-ink"
        >
          <Icon className="size-4 shrink-0 text-muted" aria-hidden="true" />
          <span className={cn("truncate font-medium", subtitle && "shrink-0 max-w-[35%] text-muted")}>{title}</span>
          {subtitle ? (
            <span
              className={cn("truncate text-ink-soft", variant === "command" && "font-mono text-[12.5px]")}
              title={subtitle}
            >
              {subtitle}
            </span>
          ) : null}
          <span className="ml-auto flex shrink-0 items-center gap-2">{meta}</span>
          <ChevronRight className={cn("size-3.5 shrink-0 text-muted transition-transform", open && "rotate-90")} aria-hidden="true" />
        </button>
        {actions ? <div className="shrink-0 pr-2">{actions}</div> : null}
      </div>
      {open || keepMounted ? (
        <div hidden={!open} className={cn("relay-fade-in pl-[26px]", !files && "pt-1 pb-2")}>{children}</div>
      ) : null}
    </div>
  );
}

function attachmentName(attachment: Attachment) {
  const value = attachment.name || attachment.path;
  if (/^(data|blob):/i.test(value)) return "";
  const path = /^https?:\/\//i.test(value) ? value.split(/[?#]/)[0] : value;
  return path.split(/[\\/]/).pop() || "";
}

function AttachmentChips({ attachments, hit }: { attachments: Attachment[]; hit?: SearchHit }) {
  const target = useContext(FileTarget);
  if (attachments.length === 0) return null;
  return (
    <div className="flex flex-wrap gap-1.5">
      {attachments.map((attachment, index) => {
        const name = attachmentName(attachment);
        return (
          <span
            key={attachment.id}
            className="inline-flex min-w-0 items-center gap-1 text-xs text-muted"
            title={attachment.path}
          >
            {target && isImageAttachment(attachment) && isLocalPath(attachment.path)
              ? <LocalImage thumbnail target={target} path={attachment.path} label={name} />
              : <Paperclip className="size-3.5 shrink-0" aria-hidden="true" />}
            <span className="break-all">{hit?.attachmentIndex === index
              ? <>{name.slice(0, hit.start)}<mark>{name.slice(hit.start, hit.end)}</mark>{name.slice(hit.end)}</>
              : name}</span>
          </span>
        );
      })}
    </div>
  );
}

function ToolOutput({ value, hit }: { value: string; hit?: SearchHit }) {
  const match = hit && value.slice(hit.start, hit.end) === hit.excerpt.text;
  return (
    <pre data-tool-output data-quote-body
      className="max-h-72 select-text overflow-auto whitespace-pre-wrap break-words rounded-lg bg-code-bg p-2.5 font-mono text-[12.5px] leading-relaxed text-ink-soft">
      {match ? <>{value.slice(0, hit.start)}<mark>{hit.excerpt.text}</mark>{value.slice(hit.end)}</> : value}
    </pre>
  );
}

function TimelineItemView({
  item,
  hit,
  reveal,
  agents,
  onOpenSubagent,
  onOpenUrl,
}: {
  item: TimelineItem;
  hit?: SearchHit;
  reveal?: ItemPosition;
  agents: ReturnType<typeof agentDetails>;
} & Pick<TimelineProps, "onOpenSubagent" | "onOpenUrl">) {
  const { t } = useI18n();
  const { kind } = item;
  const target = useContext(FileTarget);

  switch (kind.type) {
    case "userMessage":
      return (
        <div className="ml-auto w-fit max-w-[86%] space-y-2 max-lg:max-w-[90%] rounded-2xl border border-line bg-rail/70 px-4 py-2.5 text-[15px] leading-[1.75]">
          {kind.text && <MarkdownText userMessage hit={hit?.attachmentIndex == null ? hit : undefined} text={kind.text} onOpenUrl={onOpenUrl} />}
          <AttachmentChips hit={hit} attachments={kind.attachments} />
        </div>
      );
    case "assistantMessage":
      return kind.text ? (
        <MarkdownText hit={hit?.attachmentIndex == null ? hit : undefined} text={kind.text} onOpenUrl={onOpenUrl} />
      ) : (
        <div className="flex items-center gap-1 py-1 text-muted">
          <span className="size-1.5 rounded-full bg-accent relay-pulse" />
          <span className="size-1.5 rounded-full bg-accent relay-pulse [animation-delay:120ms]" />
          <span className="size-1.5 rounded-full bg-accent relay-pulse [animation-delay:240ms]" />
        </div>
      );
    case "reasoning":
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={Brain}
          title={t("timeline.reasoning")}
          subtitle={kind.summary || undefined}
          testId={`reasoning-${item.id}`}
        >
          <div className="space-y-3 text-xs leading-relaxed text-ink-soft">
            {kind.summary ? (
              <div>
                <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
                  {t("timeline.reasoningSummary")}
                </div>
                <MarkdownText text={kind.summary} onOpenUrl={onOpenUrl} />
              </div>
            ) : null}
            {kind.content ? (
              <div>
                <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
                  {t("timeline.reasoningContent")}
                </div>
                <MarkdownText text={kind.content} onOpenUrl={onOpenUrl} />
              </div>
            ) : null}
            {!kind.summary && !kind.content ? (
              <div className="text-muted">{t("timeline.commandNoOutput")}</div>
            ) : null}
          </div>
        </CollapsibleCard>
      );
    case "commandExecution": {
      const status = statusMeta(kind.status, t);
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={Terminal}
          variant="command"
          title={t("timeline.command")}
          subtitle={kind.command}
          meta={
            <>
              {kind.durationMs != null ? (
                <span className="text-xs tabular-nums text-muted">{formatDuration(kind.durationMs)}</span>
              ) : null}
              {status.tone === "success" && !kind.exitCode ? (
                <Check className="size-4 text-success" aria-label={status.label} />
              ) : (
                <Badge tone={kind.exitCode ? "danger" : status.tone}>
                  {kind.exitCode ? t("timeline.exitCode", { code: kind.exitCode }) : status.label}
                </Badge>
              )}
            </>
          }
          testId={`command-${item.id}`}
        >
          <div className="space-y-2.5">
            <div className="flex items-center gap-2 text-xs">
              {kind.cwd ? (
                <>
                  <span className="shrink-0 text-muted">{t("timeline.commandCwd")}</span>
                  <span className="min-w-0 flex-1 break-all font-mono text-ink-soft">{kind.cwd}</span>
                </>
              ) : null}
              {kind.exitCode === 0 ? (
                <span className="shrink-0 text-success">{t("timeline.exitCode", { code: kind.exitCode })}</span>
              ) : null}
            </div>
            <div className="font-mono text-xs break-all text-ink-soft">{kind.command}</div>
            <div>
              <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
                {t("timeline.commandOutput")}
              </div>
              {kind.output ? (
                <ToolOutput value={kind.output} hit={hit} />
              ) : (
                <div className="text-[11px] text-muted">{t("timeline.commandNoOutput")}</div>
              )}
            </div>
          </div>
        </CollapsibleCard>
      );
    }
    case "fileChange": {
      const status = statusMeta(kind.status, t);
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={FileDiff}
          variant="files"
          title={t("timeline.fileChange")}
          meta={
            <>
              <span className="text-xs text-muted">{t("timeline.fileCount", { count: kind.files.length })}</span>
              <DiffStats files={kind.files} />
              {status.tone !== "success" ? <Badge tone={status.tone}>{status.label}</Badge> : null}
            </>
          }
          testId={`file-change-${item.id}`}
        >
          {kind.files.length > 0 ? (
            kind.files.map((file) => (
              <FileDiffView key={file.path} file={file} defaultOpen={kind.files.length === 1} />
            ))
          ) : (
            <div className="p-3 text-xs text-muted">{t("timeline.noDiff")}</div>
          )}
        </CollapsibleCard>
      );
    }
    case "mcpToolCall": {
      const status = statusMeta(kind.status, t);
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={Plug}
          title={`${kind.server} / ${kind.tool}`}
          meta={<Badge tone={status.tone}>{status.label}</Badge>}
          testId={`mcp-${item.id}`}
        >
          <div className="space-y-3">
            {kind.argumentsJson && <JsonBlock label={t("timeline.toolArguments")} value={kind.argumentsJson} />}
            {(kind.resultJson || kind.error) && <div>
              <div className={cn("mb-1 text-xs", kind.error ? "text-danger" : "text-muted")}>
                {t(kind.error ? "timeline.toolError" : "timeline.toolResult")}
              </div>
              <ToolOutput value={[kind.resultJson, kind.error].filter(Boolean).join("\n")} hit={hit} />
            </div>}
          </div>
        </CollapsibleCard>
      );
    }
    case "dynamicToolCall": {
      const status = statusMeta(kind.status, t);
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={Wrench}
          title={kind.namespace ? `${kind.namespace} / ${kind.tool}` : kind.tool}
          meta={<Badge tone={status.tone}>{status.label}</Badge>}
          testId={`dynamic-tool-${item.id}`}
        >
          <div className="space-y-3">
            {kind.argumentsJson && <JsonBlock label={t("timeline.toolArguments")} value={kind.argumentsJson} />}
            {kind.outputJson ? (
              <div>
                <div className="mb-1 text-xs text-muted">{t("timeline.toolResult")}</div>
                <ToolOutput value={kind.outputJson} hit={hit} />
              </div>
            ) : null}
          </div>
        </CollapsibleCard>
      );
    }
    case "plan":
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={ListTodo}
          title={t("timeline.plan")}
          defaultOpen
          keepMounted
          testId={`plan-${item.id}`}
        >
          <MarkdownText hit={hit?.attachmentIndex == null ? hit : undefined} text={kind.text} onOpenUrl={onOpenUrl} />
        </CollapsibleCard>
      );
    case "contextCompaction":
      return (
        <div className="flex items-center gap-3 py-1.5" data-testid={`compaction-${item.id}`}>
          <div className="h-px flex-1 bg-line" />
          <div className="inline-flex items-center gap-1.5 rounded-full border border-line bg-panel-2/70 px-2.5 py-1 text-[10px] font-medium text-muted">
            <Minimize2 className="h-3 w-3" aria-hidden="true" />
            {t("timeline.compacted")}
          </div>
          <div className="h-px flex-1 bg-line" />
        </div>
      );
    case "subAgentActivity": {
      const status = statusMeta(kind.status, t);
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={Bot}
          title={t("timeline.subagent")}
          subtitle={kind.tool}
          meta={<Badge tone={status.tone}>{status.label}</Badge>}
          actions={
            kind.childThreadId && kind.agents.length <= 1 && onOpenSubagent ? (
              <button
                type="button"
                onClick={() => onOpenSubagent(kind.childThreadId)}
                className="inline-flex h-7 items-center gap-1 rounded-lg border border-line bg-panel px-2 text-[11px] font-medium text-accent-ink transition-colors hover:bg-accent-soft"
              >
                {t("timeline.subagentOpen")}
                <ArrowUpRight className="h-3 w-3" aria-hidden="true" />
              </button>
            ) : undefined
          }
          testId={`subagent-${item.id}`}
        >
          <div className="space-y-3 text-xs text-ink-soft">
            {kind.model || kind.reasoningEffort ? (
              <div className="flex flex-wrap gap-3 text-[11px]">
                {kind.model ? (
                  <span>
                    <span className="text-muted">{t("timeline.model")}: </span>
                    <span className="font-mono">{kind.model}</span>
                  </span>
                ) : null}
                {kind.reasoningEffort ? (
                  <span>
                    <span className="text-muted">{t("timeline.effort")}: </span>
                    {kind.reasoningEffort}
                  </span>
                ) : null}
              </div>
            ) : null}
            {kind.prompt ? (
              <div>
                <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
                  {t("timeline.subagentPrompt")}
                </div>
                <div className="whitespace-pre-wrap rounded-lg border border-line bg-panel px-3 py-2 text-[12px]">
                  {kind.prompt}
                </div>
              </div>
            ) : null}
            {kind.agents.length > 0 ? (
              <div>
                <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
                  {t("timeline.subagentAgents")}
                </div>
                <div className="space-y-1">
                  {kind.agents.map((agent) => (
                    <div
                      key={agent.threadId}
                      className="flex items-center gap-2 rounded-lg bg-panel px-2.5 py-1.5"
                    >
                      <div className="min-w-0 flex-1 space-y-1 break-words">
                        <span className="font-medium" title={agent.threadId}>
                          {agents.get(agent.threadId)?.name || agent.threadId}
                        </span>
                        {agents.get(agent.threadId)?.task && agents.get(agent.threadId)?.task !== kind.prompt &&
                          <p className="whitespace-pre-wrap text-muted">{agents.get(agent.threadId)?.task}</p>}
                        {agent.message && <p className="whitespace-pre-wrap">{agent.message}</p>}
                      </div>
                      <Badge>{agent.status || agents.get(agent.threadId)?.status || t("timeline.status.unknown")}</Badge>
                      {onOpenSubagent && (kind.agents.length > 1 || !kind.childThreadId) &&
                        <Button size="xs" variant="ghost"
                          aria-label={t("timeline.subagentOpen") + " " + (agents.get(agent.threadId)?.name || agent.threadId)}
                          onClick={() => onOpenSubagent(agent.threadId)}>
                          {t("timeline.subagentOpen")}<ArrowUpRight className="size-3" aria-hidden />
                        </Button>}
                    </div>
                  ))}
                </div>
              </div>
            ) : null}
            {!kind.childThreadId && !kind.prompt && kind.agents.length === 0 ? (
              <div className="text-muted">{t("timeline.commandNoOutput")}</div>
            ) : null}
          </div>
        </CollapsibleCard>
      );
    }
    case "image":
      if (target && isLocalPath(kind.path)) {
        return <LocalImage target={target} path={kind.path} />;
      }
      return (
        <CollapsibleCard reveal={reveal} icon={ImageIcon} title={t("timeline.image")} subtitle={kind.path}>
          <div className="break-all font-mono text-[11px] text-muted">{kind.path}</div>
        </CollapsibleCard>
      );
    case "unknown":
      return (
        <CollapsibleCard
          reveal={reveal}
          icon={CircleHelp}
          title={t("timeline.unknownItem", { type: kind.itemType })}
        >
          <div className="font-mono text-[11px] text-muted">{kind.itemType}</div>
        </CollapsibleCard>
      );
  }
}

function JsonBlock({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
        {label}
      </div>
      <pre className="max-h-56 overflow-auto rounded-lg bg-code-bg p-2.5 font-mono text-[12.5px] leading-relaxed text-ink-soft">
        {prettyJson(value)}
      </pre>
    </div>
  );
}

const messageTime = new Intl.DateTimeFormat(undefined, {
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
});

export function Timeline({
  snapshot, visit, onReference, onCopyToDraft, onOpenSubagent, onRespond, onOpenUrl, onFork, onRefreshHistory, forkBusy, sharedFolder,
}: TimelineProps) {
  const { t } = useI18n();
  const [selection, setSelection] = useState<ForkSelection | null>(null);
  const find = useFind(visit?.threadId);
  const fileThread = visit?.threadId ?? snapshot.parentThreadId ?? snapshot.threadId;
  const fileTarget = useMemo(() => fileThread ? sessionTarget(fileThread) : null, [fileThread]);
  const { scrollerRef, showLatest, scrollToLatest, highlight, divider, automatic, history, layout, toggle, reveal, hit } =
    useTimelinePosition(visit, snapshot.items, snapshot.turns, snapshot.activeTurnId, find.hit);
  const agents = useMemo(() => agentDetails(history.items), [history.items]);
  const selected = useMessageSelection(scrollerRef);
  const latest = t(automatic ? "timeline.newMessages" : "timeline.latest");

  const respond =
    onRespond ??
    (async () => {
      throw new Error("Pending responses are unavailable");
    });

  const timeline = (
    <div className="relative min-h-0 flex-1">
      <div
        ref={scrollerRef}
        className="h-full overflow-y-auto py-7"
        id="thread-timeline"
        data-testid="timeline-scroller"
      >
        <div className="thread-column flex flex-col gap-3.5">
          {history.items.length === 0 && snapshot.pendingRequests.length === 0 ? (
            <div className="flex flex-col items-center justify-center px-4 py-16 text-center">
              <div className="flex h-11 w-11 items-center justify-center text-muted">
                <MessageSquare className="h-5 w-5" aria-hidden="true" />
              </div>
              <h2 className="mt-3 text-sm font-semibold text-ink">
                {t("timeline.emptyTitle")}
              </h2>
              <p className="mt-1 max-w-sm text-xs leading-relaxed text-muted">
                {t("timeline.emptyDescription")}
              </p>
            </div>
          ) : null}

          {layout.map(({ index, hidden, work, diff }) => {
            const items = history.items;
            const item = items[index];
            if (diff) return <TurnDiffView key={"diff-" + item.turnId} diff={diff} />;
            const previous = items[index - 1];
            const next = items[index + 1];
            const user = item.kind.type === "userMessage";
            const reply = item.kind.type === "assistantMessage" && !!item.kind.text;
            const mode = user && previous?.turnId !== item.turnId ? "beforeInput"
              : reply && next?.turnId !== item.turnId ? "throughReply" : "middle";
            const blocked = forkBusy ? t("fork.busy")
              : !item.turnId?.trim() || !item.id.trim() ? t("fork.position") : undefined;
            const forkLabel = blocked ?? t(`fork.${mode}`);
            const start = !user && item.kind.type !== "contextCompaction" &&
              (!previous || previous.kind.type === "userMessage" || previous.turnId !== item.turnId);
            const { kind } = item;
            const quotable = kind.type === "userMessage" || kind.type === "assistantMessage" || kind.type === "plan";
            const tool = kind.type === "commandExecution" || kind.type === "mcpToolCall" || kind.type === "dynamicToolCall";
            const key = JSON.stringify([item.turnId, item.id]);
            const excerpt = selected?.id === key ? selected.excerpt : undefined;
            const names = kind.type === "userMessage" ? kind.attachments.map(attachmentName).filter(Boolean) : [];
            const copy = tool && excerpt ? excerpt.text : quotable ? [kind.text, ...names].filter(Boolean).join("\n") : "";
            const quote = onReference && item.turnId && (quotable || (tool && excerpt)) ? (row: Element) => {
              const text = [messageText(row), ...names].filter(Boolean).join("\n");
              if (!excerpt && !text) {
                useAppStore.getState().showToast(t("reference.empty"), "error");
                return;
              }
              onReference({
                position: { turnId: item.turnId!, itemId: item.id },
                author: tool ? "tool" : user ? "user" : kind.type === "plan" ? "plan" : "assistant",
                ...(excerpt ?? { text, selection: null, compactStart: null }),
              });
              window.getSelection()?.removeAllRanges();
            } : undefined;
            return (
              <article
                key={key}
                data-quote-id={quotable || tool ? key : undefined}
                data-timeline-index={index}
                data-highlighted={index === highlight || undefined}
                data-testid={hidden ? undefined : `timeline-item-${item.id}`}
                aria-label={user ? t("timeline.userMessage") : undefined}
                title={user && item.createdAt > 0 ? messageTime.format(timestampToMs(item.createdAt)) : undefined}
                className={cn(
                  "reveal-row relative min-w-0",
                  index === highlight && "rounded-lg bg-accent-soft outline-2 outline-offset-4 outline-accent",
                  (item.kind.type === "assistantMessage" || item.kind.type === "plan") && "text-[15px] leading-[1.8]",
                  previous && (user || start) && "mt-5",
                )}
              >
                {index === divider && (
                  <div className="mb-3 flex items-center gap-3 text-xs font-medium text-accent-ink">
                    <span className="h-px flex-1 bg-accent/40" />{t("timeline.unread")}<span className="h-px flex-1 bg-accent/40" />
                  </div>
                )}
                {work && <TurnWork {...work} toggle={toggle} />}
                {!hidden && <>
                  {start ? (
                    <div className="mb-2 flex items-baseline gap-2">
                      <span className="text-sm font-semibold">{t("timeline.assistant")}</span>
                      {item.createdAt > 0 ? (
                        <time className="text-[11.5px] tabular-nums text-muted">
                          {messageTime.format(timestampToMs(item.createdAt))}
                        </time>
                      ) : null}
                    </div>
                  ) : null}
                  <TimelineItemView
                    agents={agents}
                    reveal={index === highlight ? reveal : undefined}
                    hit={index === highlight ? hit : undefined}
                    item={item}
                    onOpenSubagent={onOpenSubagent}
                    onOpenUrl={onOpenUrl}
                  />
                  {kind.type === "userMessage" && kind.clientId && kind.text.includes(REFERENCE_LANGUAGE) && visit &&
                    <div className="flex max-h-28 flex-wrap justify-end overflow-y-auto">
                      <SentSources threadId={visit.threadId} clientId={kind.clientId} text={kind.text} />
                    </div>}
                  {(copy || ((onCopyToDraft || onFork) && user)) && <div className="mt-1 h-7">
                    <div className={cn("flex w-fit items-center gap-1",
                      excerpt ? "rounded-lg border border-line bg-panel shadow-sm" : "row-tools",
                      excerpt && selected?.placement ? "absolute z-10" : user ? "ml-auto" : "-ml-1.5")}
                      style={excerpt ? selected?.placement : undefined} onMouseDown={(event) => event.preventDefault()}>
                      {copy && <CopyButton label={t(excerpt ? "reference.copySelection" : user ? "reference.copyUser" :
                        kind.type === "plan" ? "reference.copyPlan" : "timeline.copy")} text={excerpt?.text ?? copy} />}
                      {quote && <Button size="xs" variant="ghost" icon={Quote}
                        onClick={(event) => quote(event.currentTarget.closest("article")!)}>
                        {t(excerpt ? "reference.selection" : "reference.quote")}
                      </Button>}
                      {!excerpt && onCopyToDraft && kind.type === "userMessage" && visit &&
                        <CopyToDraft threadId={visit.threadId} message={kind} onCopy={onCopyToDraft} />}
                      {!excerpt && onFork && (user || reply) && (
                        <Button
                          variant="ghost" size="icon-sm" className="text-muted"
                          title={forkLabel} aria-label={forkLabel} disabled={!!blocked}
                          onClick={() => setSelection({ item, mode })}
                        >
                          <GitFork className="size-[15px]" aria-hidden="true" />
                        </Button>
                      )}
                    </div>
                  </div>}
                </>}
              </article>
            );
          })}

          {snapshot.pendingRequests.map((request) => (
            <PendingRequestCard
              key={requestKey(visit?.threadId ?? "", request)}
              threadId={visit?.threadId}
              items={snapshot.items}
              request={request}
              onRespond={respond}
              onOpenUrl={onOpenUrl}
            />
          ))}
        </div>
      </div>
      {selection && onFork && (
        <ForkDialog
          selection={selection}
          sharedFolder={sharedFolder}
          activeGoal={snapshot.goal?.status === "active"}
          blocked={forkBusy}
          onClose={() => setSelection(null)}
          onFork={onFork}
          onRefreshHistory={onRefreshHistory}
        />
      )}
      {showLatest ? (
        <button
          type="button"
          title={latest}
          aria-label={latest}
          onClick={scrollToLatest}
          className="absolute bottom-4 left-1/2 flex h-9 min-w-9 -translate-x-1/2 items-center justify-center gap-1 rounded-full border border-line bg-panel px-2.5 text-xs text-ink-soft shadow-md hover:bg-panel-2"
        >
          <ArrowDown className="size-4" aria-hidden="true" />{automatic && latest}
        </button>
      ) : null}
    </div>
  );

  return (
    <>
      {find.request ? <FindBar find={find} /> : null}
      {history.waiting && <div className="text-center text-sm text-muted" role="status">{t("common.loading")}</div>}
      {history.failed && <button type="button" onClick={() => void history.retry()}>{t("thread.refreshHistory")}</button>}
      <FileTarget value={fileTarget}>{timeline}</FileTarget>
    </>
  );
}
