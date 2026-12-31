import { useImperativeHandle, type Ref, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useIsFetching, useQueryClient } from "@tanstack/react-query";
import {
  ChevronDown,
  CornerDownRight,
  FileText,
  Folder,
  ImagePlus,
  ListPlus,
  Pencil,
  ArrowUp,
  ChartNoAxesColumnIncreasing,
  ListChecks,
  Paperclip,
  Quote,
  ShieldCheck,
  Square,
  Target,
  Trash2,
  X,
} from "lucide-react";

import { targetKey } from "../lib/conversations";
import { useComposerInteraction } from "../hooks/useComposerInteraction";
import { useI18n } from "../i18n";
import { cn } from "../lib/cn";
import { approvalPresets, resolveComposerModel } from "../lib/composerOptions";
import { basename, isMacPlatform, truncateMiddle } from "../lib/format";
import type {
  ApprovalPreset,
  CodexDefaults,
  CollaborationModeInfo,
  ConversationTarget,
  Draft,
  DraftInput,
  FileSearchResult,
  ModelInfo,
  QueuedMessage,
  ReferenceSnapshot,
  TextSelection,
  ThreadSnapshot,
} from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { queryKeys } from "../lib/queries";
import { DeliveryRecovery, QueueControls } from "./DeliveryStatus";
import { isThreadBusy } from "../stores/threadStore";
import { ReferenceCards, ReferencePicker, ReferencePreview } from "./References";
import { Button } from "./ui/Button";
import { DropdownMenu, type MenuAction } from "./ui/Menu";
import { Spinner } from "./ui/Status";

interface MentionState {
  query: string;
  start: number;
  end: number;
}

function EffortIcon({ level, count }: { level: number; count: number }) {
  if (level < 0) return <ChartNoAxesColumnIncreasing className="size-4 shrink-0" aria-hidden="true" />;
  const step = 20 / count;
  const width = Math.min(2.5, step * 0.6);
  return (
    <svg viewBox="0 0 20 16" className="h-4 w-5 shrink-0 fill-current" aria-hidden="true">
      {Array.from({ length: count }, (_, index) => {
        const height = count === 1 ? 12 : 3 + (11 * index) / (count - 1);
        return (
          <rect
            key={index}
            x={step * (index + 0.5) - width / 2}
            y={15 - height}
            width={width}
            height={height}
            rx="1"
            opacity={index <= level ? 1 : 0.22}
          />
        );
      })}
    </svg>
  );
}

export interface ComposerHandle {
  addReference: (row: ReferenceSnapshot) => void;
}

export interface ComposerProps {
  ref?: Ref<ComposerHandle>;
  projectName?: string;
  target: ConversationTarget;
  snapshot: ThreadSnapshot | null;
  draft?: Draft | null;
  defaults?: CodexDefaults;
  defaultsPending?: boolean;
  models?: ModelInfo[];
  collaborationModes?: CollaborationModeInfo[];
  defaultApprovalPreset?: ApprovalPreset;
  archived?: boolean;
  multiRoot?: boolean;
  folderRevision?: number;
}

const noModels: ModelInfo[] = [];
const noMentionResults: FileSearchResult[] = [];

function detectMention(value: string, caret: number): MentionState | null {
  const before = value.slice(0, caret);
  const match = /(?:^|\s)@([^\s@]*)$/.exec(before);
  if (!match) return null;
  const query = match[1] ?? "";
  const atIndex = before.length - query.length - 1;
  return { query, start: atIndex, end: caret };
}

// Textarea offsets are UTF-16 code units. An omitted range means the end.
function selectionOf(node: HTMLTextAreaElement): TextSelection | undefined {
  const { selectionStart: start, selectionEnd: end, selectionDirection } = node;
  if (start === node.value.length) return undefined;
  return selectionDirection === "backward" ? { anchor: end, focus: start } : { anchor: start, focus: end };
}

export function Composer({
  ref,
  projectName,
  target,
  snapshot,
  draft,
  defaults,
  defaultsPending = false,
  models: knownModels,
  collaborationModes,
  defaultApprovalPreset = "codexDefault",
  archived = false,
  multiRoot = false,
  folderRevision,
}: ComposerProps) {
  const { t } = useI18n();
  const modifier = isMacPlatform() ? "⌘" : "Ctrl";
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const isDraft = snapshot == null;
  const draftLoading = isDraft && draft === undefined;
  const models = knownModels ?? noModels;
  const input = useComposerInteraction(target, snapshot, draft ?? null, archived);
  const { text, attachments } = input.value;
  const options = snapshot?.options ?? input.value.options;
  const {
    running, busyAction, deliveryBusy, inlineError, dismissError, removingQueueId, removeQueueItem,
    pickImage, pasteImages, removeAttachment, changeOptions, changeGoal, stopTurn,
  } = input;
  const [goalEditing, setGoalEditing] = useState(false);
  const [goalDraft, setGoalDraft] = useState(snapshot?.goal?.objective ?? "");

  const [mention, setMention] = useState<MentionState | null>(null);
  const [mentionData, setMentionData] = useState<{ key: string; results: FileSearchResult[] }>({
    key: "",
    results: [],
  });
  const [mentionLoadingKey, setMentionLoadingKey] = useState<string | null>(null);
  const [mentionIndex, setMentionIndex] = useState(0);

  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);
  const selection = input.value.selection;
  const conversationKey = targetKey(target);
  useLayoutEffect(() => {
    const node = textareaRef.current;
    if (!node || composing.current || node.value !== text) return;
    const { anchor, focus } = selection ?? { anchor: text.length, focus: text.length };
    const start = Math.min(anchor, focus);
    const end = Math.max(anchor, focus);
    const backwards = anchor > focus;
    if (node.selectionStart !== start || node.selectionEnd !== end ||
        (start !== end && (node.selectionDirection === "backward") !== backwards)) {
      node.setSelectionRange(start, end, backwards ? "backward" : "forward");
    }
  }, [conversationKey, text, selection]);

  const rememberSelection = (node: HTMLTextAreaElement) => {
    if (composing.current || node.value !== text || !text) return;
    const next = selectionOf(node);
    if (selection?.anchor !== next?.anchor || selection?.focus !== next?.focus) {
      input.edit({ selection: next });
    }
  };
  const selectedMentionRef = useRef<HTMLButtonElement>(null);
  const mentionSeq = useRef(0);

  useEffect(() => {
    const node = textareaRef.current;
    if (!node) return;
    node.style.height = "auto";
    node.style.height = `${Math.max(46, Math.min(node.scrollHeight || 46, 224))}px`;
  }, [text]);

  const recovery = target.kind === "newIndependent" && input.value.submissionId
    && draft?.input.submissionId === input.value.submissionId ? draft.recovery : undefined;
  const canSearch = target.kind !== "newIndependent" || (!!recovery && recovery.phase !== "reserved");
  const retryBlocked = recovery?.canRetry === false;
  const mentionKey = mention && canSearch
    ? `${mention.start}:${mention.end}:${mention.query}:${folderRevision ?? ""}`
    : "";
  const mentionResults = mentionData.key === mentionKey ? mentionData.results : noMentionResults;
  const mentionLoading = mentionLoadingKey === mentionKey;
  useEffect(() => {
    selectedMentionRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [mentionIndex, mentionResults]);
  useEffect(() => {
    if (!mention || !canSearch) return;
    const seq = ++mentionSeq.current;
    const timer = setTimeout(() => {
      if (seq !== mentionSeq.current) return;
      setMentionLoadingKey(mentionKey);
      void ipc.filesSearch(target, mention.query)
        .then((results) => {
          if (seq !== mentionSeq.current) return;
          setMentionData({ key: mentionKey, results: results.slice(0, 12) });
          setMentionIndex(0);
        })
        .catch(() => {
          if (seq !== mentionSeq.current) return;
          setMentionData({ key: mentionKey, results: [] });
        })
        .finally(() => {
          if (seq === mentionSeq.current) setMentionLoadingKey(null);
        });
    }, 160);
    return () => { clearTimeout(timer); mentionSeq.current++; };
    // mentionKey is a stable serialization of the mention state.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ipc, mentionKey, conversationKey, canSearch]);

  const refreshModels = () => {
    void queryClient.refetchQueries(
      { queryKey: queryKeys.models, type: "active", stale: true },
      { cancelRefetch: false },
    );
  };
  const visibleModels = useMemo(() => models.filter((model) => !model.hidden), [models]);
  const { modelValue, modelLabel, reasoningOptions, supportsImages, effort, deliveryOptions, changeModel } =
    resolveComposerModel(models, options, snapshot, defaults);
  const effortLabel = (id: string) => {
    const key = `composer.effort.${id}`;
    const label = t(key);
    return label === key ? id : label;
  };
  const effortIcon = (level: number) => <EffortIcon level={level} count={reasoningOptions.length} />;
  const planAvailable = collaborationModes?.some(
    (mode) =>
      mode.mode?.toLowerCase() === "plan" || mode.name.toLowerCase() === "plan",
  );
  const selectedPreset = options?.approvalPreset === "appDefault"
    ? null : options?.approvalPreset ?? recovery?.sessionApprovalPreset;
  const approvalPreset = selectedPreset ?? defaultApprovalPreset;
  const codexApproval = snapshot?.codexApprovalPreset ?? defaults?.approvalPreset;
  const approvalChoices = approvalPresets.filter((id) =>
    id !== "codexDefault" || isDraft || approvalPreset === id,
  );
  const approvalLabel = (id: ApprovalPreset) => {
    const label = t(`composer.preset.${id}`);
    return id === "codexDefault" && codexApproval
      ? `${t(`composer.preset.${codexApproval}`)} · ${label}`
      : label;
  };
  const planMode = options?.planMode ?? false;
  const planBlocked = isDraft && planMode && !planAvailable;
  const references = input.value.references ?? [];
  const hasContent = text.trim().length > 0 || attachments.length > 0 || !!references.length;
  const controlsDisabled = draftLoading || archived || busyAction !== null;
  const optionsLocked = !!snapshot && isThreadBusy(snapshot);
  // An existing thread can render its queue before its own draft arrives.
  const fetchingDraft = useIsFetching({ queryKey: queryKeys.draft(target) });
  const canRestore = !controlsDisabled && draft !== undefined && !fetchingDraft &&
    !hasContent;
  const [picker, setPicker] = useState(false);
  const [preview, setPreview] = useState<DraftInput>();
  const destination = [projectName ?? t("sidebar.independent"), snapshot?.title || t("thread.untitled")].join(" · ");
  const referenceDisabled = controlsDisabled || draft === undefined;
  function addReferences(rows: ReferenceSnapshot[]) {
    if (referenceDisabled) {
      input.showError(t("reference.wait"));
      return;
    }
    input.dismissError();
    input.edit((value) => ({ references: [...(value.references ?? []), ...rows] }));
    setPicker(false);
    textareaRef.current?.focus({ preventScroll: true });
  }
  useImperativeHandle(ref, () => ({ addReference: (row) => addReferences([row]) }));
  // Codex would drop images for a text-only model without a word.
  const modelPending = !knownModels || (!options?.model && defaultsPending);
  const textOnly = !modelPending && supportsImages === false;
  const holdsImages = attachments.length > 0 && (modelPending || textOnly);
  // A turn at work keeps its model. Only the backend knows whether that one reads images.
  const canAddImages = running || !textOnly;
  const queueNote = (item: QueuedMessage) => {
    if (textOnly && item.attachments.length > 0 && !item.deliveryUncertain) return "composer.queueNeedsImages";
    if (!item.heldForImages) return null;
    if (!supportsImages) return "composer.queueNeedsImages";
    return running ? null : "composer.queueNeedsImages";
  };
  const queueHint = (item: QueuedMessage) => {
    const note = queueNote(item);
    return item.deliveryUncertain ? "composer.uncertainHint" : note ? `${note}Hint` : "composer.queueHint";
  };

  const updateMentionFromCaret = (value: string, caret: number) => {
    const next = canSearch ? detectMention(value, caret) : null;
    setMention(next);
    if (!next) {
      mentionSeq.current += 1;
      setMentionData({ key: "", results: [] });
      setMentionLoadingKey(null);
      setMentionIndex(0);
    }
  };

  const submit = async (intent?: "send" | "queue" | "steer") => {
    if (planBlocked || retryBlocked || (holdsImages && intent !== "steer")) return;
    if (await input.submit(intent, deliveryOptions)) updateMentionFromCaret("", 0);
  };

  const onPaste = (event: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const items = Array.from(event.clipboardData?.items ?? []);
    const files = items
      .filter((item) => item.kind === "file" && item.type.startsWith("image/"))
      .map((item) => item.getAsFile())
      .filter((file): file is File => file != null);
    if (files.length === 0) return;
    // Office programs copy text together with a picture of it. The text is pasted as usual.
    if (textOnly && items.some((item) => item.type === "text/plain")) return;
    if (!canAddImages) {
      if (!holdsImages) input.showError(t("composer.noImages"));
      return;
    }
    event.preventDefault();
    pasteImages(files);
  };

  const showMentionRoots = multiRoot || new Set(mentionResults.map((result) => result.root)).size > 1;

  const selectMention = (result: FileSearchResult) => {
    if (!mention) return;
    const before = text.slice(0, mention.start);
    const after = text.slice(mention.end);
    // A project can change its primary while the text is in a draft or queue.
    const projectMention = target.kind === "newProject" || snapshot?.projectId != null;
    const referencePath = projectMention ? result.absolutePath : result.path;
    const quotedPath = /[\s"]/u.test(referencePath)
      ? `"${referencePath.replaceAll('"', '\\"')}"`
      : referencePath;
    const insertion = `@${quotedPath}${after.startsWith(" ") ? "" : " "}`;
    const next = before + insertion + after;
    const caret = before.length + insertion.length;
    input.edit({ text: next, selection: caret === next.length ? undefined : { anchor: caret, focus: caret } });
    setMention(null);
    setMentionData({ key: "", results: [] });
    setMentionLoadingKey(null);
    queueMicrotask(() => {
      textareaRef.current?.focus();
      textareaRef.current?.setSelectionRange(caret, caret);
    });
  };

  const onTextareaKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const native = event.nativeEvent as unknown as { isComposing?: boolean; keyCode?: number };
    if (composing.current || native.isComposing || event.keyCode === 229) return;

    if (mention && event.key === "Escape") {
      event.preventDefault();
      mentionSeq.current += 1;
      setMention(null);
      setMentionData({ key: "", results: [] });
      setMentionLoadingKey(null);
      return;
    }
    if (mention && mentionResults.length > 0) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        setMentionIndex((current) => (current + 1) % mentionResults.length);
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        setMentionIndex(
          (current) => (current - 1 + mentionResults.length) % mentionResults.length,
        );
        return;
      }
      if (
        (event.key === "Enter" || event.key === "Tab") &&
        !event.shiftKey &&
        !event.metaKey &&
        !event.ctrlKey
      ) {
        event.preventDefault();
        selectMention(mentionResults[mentionIndex] ?? mentionResults[0]);
        return;
      }
    }

    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    void submit(running && (event.metaKey || event.ctrlKey) ? "steer" : "send");
  };

  const saveGoal = async () => {
    const objective = goalDraft.trim();
    if ((!objective && !snapshot?.goal) || await changeGoal(objective)) setGoalEditing(false);
  };

  const clearGoal = async () => {
    if (await changeGoal("")) {
      setGoalEditing(false);
      setGoalDraft("");
    }
  };

  const showGoalBar = Boolean(snapshot?.goal) || goalEditing;
  const sendLabel = t(running ? "composer.queue" : "composer.send");
  const sendHint = running ? t("composer.steerShortcut", { modifier }) : t("composer.hint");
  const sendMenuItems: MenuAction[] = running
    ? [
        {
          id: "queue",
          label: t("composer.queue"),
          icon: ListPlus,
          shortcut: "Enter",
          disabled: !hasContent || deliveryBusy || archived || holdsImages,
          onSelect: () => void submit("queue"),
        },
        {
          id: "steer",
          label: t("composer.steer"),
          icon: CornerDownRight,
          shortcut: `${modifier} Enter`,
          disabled: !hasContent || deliveryBusy || archived,
          onSelect: () => void submit("steer"),
        },
      ]
    : [];

  return (
    <div className="thread-column shrink-0 space-y-2 pt-2 pb-6">
      {picker && <ReferencePicker target={destination} onClose={() => setPicker(false)} onAdd={addReferences} />}
      {preview && <ReferencePreview input={preview} onClose={() => setPreview(undefined)} />}
      {showGoalBar ? (
        <div className="flex items-center gap-2 py-2 text-xs">
          <Target className="h-3.5 w-3.5 shrink-0 text-accent" aria-hidden="true" />
          <span className="shrink-0 text-[10px] font-semibold uppercase tracking-[0.06em] text-muted">
            {t("composer.goal")}
          </span>
          {goalEditing ? (
            <input
              autoFocus
              aria-label={t("composer.goalPlaceholder")}
              value={goalDraft}
              onChange={(event) => setGoalDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing) return;
                if (event.key === "Enter") {
                  event.preventDefault();
                  void saveGoal();
                } else if (event.key === "Escape") {
                  setGoalEditing(false);
                  setGoalDraft(snapshot?.goal?.objective ?? "");
                }
              }}
              placeholder={t("composer.goalPlaceholder")}
              disabled={archived || busyAction !== null}
              className="h-7 min-w-0 flex-1 rounded-md border border-line bg-panel px-2 text-xs text-ink outline-none focus:border-accent"
            />
          ) : (
            <span className="min-w-0 flex-1 truncate text-ink-soft" title={snapshot?.goal?.objective}>
              {snapshot?.goal?.objective}
            </span>
          )}
          {snapshot?.goal && snapshot.goal.tokensUsed > 0 && !goalEditing ? (
            <span className="hidden shrink-0 text-[10px] tabular-nums text-muted sm:inline">
              {t("composer.goalTokens", { used: snapshot.goal.tokensUsed })}
            </span>
          ) : null}
          {goalEditing ? (
            <>
              <Button
                variant="ghost"
                size="xs"
                onClick={() => {
                  setGoalEditing(false);
                  setGoalDraft(snapshot?.goal?.objective ?? "");
                }}
                disabled={busyAction !== null}
              >
                {t("common.cancel")}
              </Button>
              <Button
                variant="primary"
                size="xs"
                onClick={() => void saveGoal()}
                disabled={busyAction !== null}
              >
                {t("composer.goalSave")}
              </Button>
            </>
          ) : (
            <>
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label={t("composer.goalEdit")}
                title={t("composer.goalEdit")}
                onClick={() => {
                  setGoalDraft(snapshot?.goal?.objective ?? "");
                  setGoalEditing(true);
                }}
                disabled={archived || busyAction !== null}
              >
                <Pencil className="h-3.5 w-3.5" aria-hidden="true" />
              </Button>
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label={t("composer.goalClear")}
                title={t("composer.goalClear")}
                onClick={() => void clearGoal()}
                disabled={archived || busyAction !== null}
              >
                <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
              </Button>
            </>
          )}
        </div>
      ) : null}

      <DeliveryRecovery key={conversationKey} target={target} queue={snapshot?.queue ?? []}
        busy={deliveryBusy} archived={archived} onSettled={input.settleReceipt} />
      {input.held.length > 0 && (
        <div className="max-h-32 space-y-2 overflow-y-auto text-xs">
          <p className="text-warning">{t("composer.heldHint")}</p>
          {input.held.map((row) => (
            <div key={row.revision} className="flex items-start gap-2 rounded-xl bg-panel-2 px-3 py-2">
              <div className="min-w-0 flex-1 whitespace-pre-wrap break-words">
                {row.input.text}
                {!!row.input.references?.length && <Button size="xs" variant="ghost" icon={Quote}
                  onClick={() => setPreview(row.input)}>
                  {t("reference.preview")} ({row.input.references.length})
                </Button>}
                {row.input.attachments.map((file) => <div key={file.id} className="text-muted">{file.name}</div>)}
              </div>
              <Button size="xs" variant="ghost"
                disabled={!canRestore}
                title={hasContent ? t("composer.restoreEmpty") : undefined}
                onClick={() => void input.restoreHeld(row)}>
                {t("composer.restoreHeld")}
              </Button>
              <Button size="xs" variant="ghost" disabled={controlsDisabled}
                onClick={() => void input.discardHeld(row.revision)}>
                {t("composer.discardHeld")}
              </Button>
            </div>
          ))}
        </div>
      )}

      {snapshot && snapshot.queue.length > 0 ? (
        <div
          className="flex max-h-32 flex-wrap items-center gap-1.5 overflow-y-auto py-1"
          aria-label={t("composer.queueTitle")}
        >
          <span className="mr-0.5 inline-flex items-center gap-1 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
            <ListPlus className="h-3 w-3" aria-hidden="true" />
            {t("composer.queueTitle")}
          </span>
          <QueueControls key={snapshot.queue[0].id} head={snapshot.queue[0]} disabled={archived || deliveryBusy} />
          {snapshot.queue.map((item) => (
            <span
              key={item.id}
              title={`${item.text}\n${t(queueHint(item))}`}
              className="inline-flex max-w-[260px] items-center gap-1 rounded-md bg-panel-2 py-0.5 pl-2.5 pr-1 text-[11px] text-ink-soft"
            >
              {item.deliveryUncertain && (
                <button
                  type="button"
                  className="shrink-0 text-warning underline"
                  title={t("composer.uncertainHint")}
                  disabled={!canRestore}
                  onClick={() => {
                    // Let the user check history and edit before manually resending.
                    input.edit({ text: item.text, attachments: item.attachments, references: item.references, selection: undefined });
                    textareaRef.current?.focus();
                  }}
                >
                  {t("composer.uncertainDelivery")}
                </button>
              )}
              {queueNote(item) ? (
                <span className="shrink-0 text-warning">{t(queueNote(item)!)}</span>
              ) : null}
              {!!item.references?.length && <button type="button" className="inline-flex items-center gap-1 text-accent-ink"
                aria-label={t("reference.preview")} onClick={() => setPreview({ text: item.text, attachments: item.attachments, references: item.references })}>
                <Quote className="size-3" aria-hidden />{item.references.length}
              </button>}
              <span className="truncate">{truncateMiddle(item.text || item.references?.[0]?.text || t("timeline.attachment"), 64)}</span>
              <button
                type="button"
                aria-label={t("composer.queueRemove")}
                title={t("composer.queueRemove")}
                disabled={removingQueueId === item.id || archived}
                onClick={() => void removeQueueItem(item.id)}
                className="rounded-full p-0.5 text-muted hover:bg-panel-2 hover:text-ink disabled:opacity-40"
              >
                <X className="h-3 w-3" aria-hidden="true" />
              </button>
            </span>
          ))}
        </div>
      ) : null}

      <div
        className={cn(
          "composer-box relative rounded-[18px] border border-line-strong bg-canvas px-4 pb-3",
          archived && "opacity-80",
        )}
      >
        {mention ? (
          <div className="absolute bottom-full left-0 right-0 z-30 mb-2 overflow-hidden rounded-xl border border-line bg-panel shadow-[var(--shadow)]">
            <div className="flex items-center justify-between border-b border-line px-3 py-1.5 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
              <span>{t("composer.mentionFiles")}</span>
              {mentionLoading ? <Spinner className="h-3 w-3" /> : null}
            </div>
            <div className="max-h-[min(14rem,30vh)] overflow-y-auto p-1">
              {mentionLoading && mentionResults.length === 0 ? (
                <div className="px-2.5 py-2 text-xs text-muted">{t("composer.mentionLoading")}</div>
              ) : mentionResults.length === 0 ? (
                <div className="px-2.5 py-2 text-xs text-muted">{t("composer.mentionEmpty")}</div>
              ) : (
                mentionResults.map((result, index) => (
                  <button
                    key={result.absolutePath || `${result.root}:${result.path}`}
                    ref={index === mentionIndex ? selectedMentionRef : null}
                    type="button"
                    title={result.absolutePath || `${result.root}/${result.path}`}
                    onMouseDown={(event) => event.preventDefault()}
                    onClick={() => selectMention(result)}
                    onMouseMove={() => setMentionIndex(index)}
                    className={cn(
                      "flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs",
                      index === mentionIndex
                        ? "bg-accent-soft text-accent-ink"
                        : "text-ink-soft hover:bg-panel-2",
                    )}
                  >
                    {result.matchType === "directory" ? (
                      <Folder className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                    ) : (
                      <FileText className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                    )}
                    <span className="min-w-0 flex-1">
                      <span className="block truncate font-mono">{result.path}</span>
                      {showMentionRoots ? (
                        <span className="block truncate font-mono text-[10px] text-muted" title={result.root}>
                          {result.root}
                        </span>
                      ) : null}
                    </span>
                  </button>
                ))
              )}
            </div>
          </div>
        ) : null}

        {!!references.length && <ReferenceCards references={references} target={destination} disabled={referenceDisabled}
          onPreview={() => setPreview({ text, attachments, references })}
          onRemove={(index) => {
            input.dismissError();
            input.edit({ references: references.filter((_, i) => index !== i) });
          }} />}

        {attachments.length > 0 ? (
          <div className="flex max-h-16 flex-wrap gap-1.5 overflow-y-auto pt-2.5">
            {attachments.map((attachment) => (
              <span
                key={attachment.id}
                title={attachment.path}
                className="inline-flex max-w-[220px] items-center gap-1.5 rounded-lg border border-line bg-panel-2/60 py-1 pl-2 pr-1 text-[11px] text-ink-soft"
              >
                <ImagePlus className="h-3 w-3 shrink-0 text-accent" aria-hidden="true" />
                <span className="truncate">{attachment.name || basename(attachment.path)}</span>
                <button
                  type="button"
                  aria-label={t("composer.removeAttachment")}
                  disabled={archived}
                  onClick={() => removeAttachment(attachment.id)}
                  className="rounded p-0.5 text-muted hover:bg-panel-3 hover:text-ink"
                >
                  <X className="h-3 w-3" aria-hidden="true" />
                </button>
              </span>
            ))}
          </div>
        ) : null}

        <textarea
          ref={textareaRef}
          autoFocus={isDraft}
          value={text}
          onCompositionStart={() => { composing.current = true; }}
          onCompositionEnd={(event) => {
            composing.current = false;
            rememberSelection(event.currentTarget);
          }}
          onSelect={(event) => rememberSelection(event.currentTarget)}
          onBlur={(event) => {
            rememberSelection(event.currentTarget);
            input.flush();
          }}
          onChange={(event) => {
            const next = event.target.value;
            input.edit({ text: next, selection: selectionOf(event.currentTarget) });
            dismissError();
            updateMentionFromCaret(next, event.target.selectionStart ?? next.length);
          }}
          onClick={(event) =>
            updateMentionFromCaret(text, event.currentTarget.selectionStart ?? text.length)
          }
          onKeyUp={(event) => {
            if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) {
              updateMentionFromCaret(text, event.currentTarget.selectionStart ?? text.length);
            }
          }}
          onKeyDown={onTextareaKeyDown}
          onPaste={onPaste}
          disabled={archived}
          rows={1}
          placeholder={
            isDraft
              ? t("composer.placeholderDraft")
              : running
                ? t("composer.placeholderRunning")
                : t("composer.placeholderIdle")
          }
          aria-label={t("composer.placeholderIdle")}
          className="block max-h-[25vh] min-h-[60px] w-full resize-none bg-transparent pb-2 pt-4 text-[15px] leading-relaxed text-ink outline-none placeholder:text-muted-2 disabled:cursor-not-allowed"
        />

        <div className="-mr-1 -ml-2 flex flex-wrap items-center justify-between gap-1">
          <div className="flex min-w-0 items-center gap-1 max-lg:gap-0">
            <Button
              variant="ghost"
              size="icon"
              disabled={archived || busyAction !== null || !canAddImages}
              title={t(canAddImages ? "composer.addImage" : "composer.noImages")}
              aria-label={t("composer.addImage")}
              onClick={() => void pickImage()}
            >
              <Paperclip className="size-[17px]" aria-hidden="true" />
            </Button>
            <Button size="icon" variant="ghost" title={t("reference.pick")} aria-label={t("reference.pick")}
              disabled={referenceDisabled} onClick={() => setPicker(true)}>
              <Quote className="size-4" aria-hidden />
            </Button>
            <button
              type="button"
              aria-pressed={planMode}
              disabled={optionsLocked || controlsDisabled || (!planAvailable && !planBlocked)}
              title={planAvailable ? t("composer.planMode") : t("composer.planUnavailable")}
              onClick={() => void changeOptions({ planMode: !planMode })}
              className={cn(
                "inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-xs font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-45",
                planMode
                  ? "bg-accent-soft text-accent-ink"
                  : "text-muted hover:bg-panel-2 hover:text-ink",
              )}
            >
              <ListChecks className="size-4" aria-hidden="true" />
              {t("composer.planMode")}
            </button>
            {!isDraft && !snapshot?.goal && !goalEditing ? (
              <button
                type="button"
                disabled={controlsDisabled}
                title={t("thread.setGoal")}
                aria-label={t("thread.setGoal")}
                onClick={() => {
                  setGoalDraft("");
                  setGoalEditing(true);
                }}
                className="inline-flex size-8 items-center justify-center rounded-lg text-muted transition-colors hover:bg-panel-2 hover:text-ink disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Target className="size-4" aria-hidden="true" />
              </button>
            ) : null}
            <CompactSelect
              label={t("composer.approval")}
              icon={<ShieldCheck className="size-4" aria-hidden="true" />}
              value={selectedPreset ?? ""}
              defaultLabel={isDraft ? t("composer.approvalDefault") : undefined}
              effectiveLabel={approvalLabel(approvalPreset)}
              options={approvalChoices.map((id) => ({ id, label: approvalLabel(id) }))}
              disabled={draftLoading || archived || optionsLocked || busyAction === "send"}
              busy={busyAction !== null}
              title={optionsLocked ? t("composer.optionsLocked") : t(`composer.presetDesc.${approvalPreset}`)}
              onChange={(value) => void changeOptions({ approvalPreset: (value || null) as ApprovalPreset | null })}
            />
          </div>

          <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-1 max-lg:gap-0">
            <CompactSelect
              label={t("composer.model")}
              onOpen={refreshModels}
              value={modelValue}
              defaultLabel={t("composer.modelDefault")}
              effectiveLabel={modelLabel}
              options={visibleModels.map((model) => ({ id: model.id, label: model.displayName }))}
              disabled={draftLoading || archived || optionsLocked || busyAction === "send"}
              busy={busyAction !== null}
              title={t(optionsLocked ? "composer.optionsLocked" : "composer.model")}
              onChange={(value) => void changeOptions(changeModel(value))}
            />

            <CompactSelect
              label={t("composer.reasoning")}
              onOpen={refreshModels}
              icon={effortIcon(reasoningOptions.findIndex((option) => option.reasoningEffort === effort))}
              value={options?.thinking ?? ""}
              defaultLabel={t("composer.reasoningDefault")}
              effectiveLabel={effort && effortLabel(effort)}
              options={reasoningOptions.map(({ reasoningEffort: id, description }, index) => ({
                id, label: effortLabel(id), icon: effortIcon(index), title: description,
              }))}
              disabled={draftLoading || archived || reasoningOptions.length === 0}
              busy={busyAction !== null}
              title={t(optionsLocked ? "composer.nextEffort" : "composer.reasoning")}
              onChange={(value) => void changeOptions({ thinking: value || null })}
            />

            {running ? (
              <button
                type="button"
                disabled={archived || busyAction !== null}
                title={t("composer.stopTurn")}
                aria-label={t("composer.stopTurn")}
                onClick={() => void stopTurn()}
                className="inline-flex h-8 w-8 items-center justify-center rounded-lg text-muted transition-colors hover:bg-danger-soft hover:text-danger disabled:opacity-45"
              >
                <Square className="h-3.5 w-3.5 fill-current" aria-hidden="true" />
              </button>
            ) : null}

            <div className="ml-1.5 flex items-center">
              <Button
                variant="primary"
                size="sm"
                className={cn(
                  "h-[34px] shadow-none disabled:bg-accent disabled:opacity-35",
                  running ? "rounded-r-none" : "w-[34px] rounded-full p-0",
                )}
                aria-label={sendLabel}
                aria-keyshortcuts="Enter"
                title={`${sendLabel} (Enter) · ${sendHint}`}
                disabled={archived || deliveryBusy || planBlocked || retryBlocked || holdsImages || !hasContent}
                onClick={() => void submit()}
              >
                {busyAction === "send" || busyAction === "queue" || busyAction === "compact" ? (
                  <Spinner className="size-4" />
                ) : running ? (
                  <><ListPlus className="size-4" aria-hidden="true" />{t("composer.queue")}</>
                ) : (
                  <ArrowUp className="size-5" strokeWidth={2.4} aria-hidden="true" />
                )}
              </Button>
              {running ? (
                <DropdownMenu
                  label={t("composer.sendMenu")}
                  items={sendMenuItems}
                  trigger={
                    <Button
                      variant="primary"
                      size="sm"
                      className="h-[34px] rounded-l-none border-l border-panel/25 px-1.5 shadow-none disabled:bg-accent disabled:opacity-35"
                      aria-label={t("composer.sendMenu")}
                      disabled={archived || deliveryBusy || !hasContent}
                    >
                      <ChevronDown className="size-3.5" aria-hidden="true" />
                    </Button>
                  }
                />
              ) : null}
            </div>
          </div>
        </div>
      </div>
      {planBlocked && collaborationModes ? (
        <div role="alert" className="text-xs text-warning">{t("composer.draftPlanUnavailable")}</div>
      ) : null}
      {holdsImages ? (
        <div
          role={modelPending ? "status" : "alert"}
          className={cn("text-xs", modelPending ? "text-muted" : "text-warning")}
        >
          {t(modelPending ? "composer.checkingImages" : "composer.noImages")}
        </div>
      ) : null}
      {inlineError ? (
        <div
          role="alert"
          className="flex items-start gap-2 rounded-xl border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger"
        >
          <span className="min-w-0 flex-1">{inlineError}</span>
          <button
            type="button"
            onClick={() => dismissError()}
            aria-label={t("common.dismiss")}
            className="rounded p-0.5 opacity-70 hover:opacity-100"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      ) : null}
    </div>
  );
}

function CompactSelect({
  label,
  icon,
  value,
  options,
  defaultLabel,
  effectiveLabel,
  disabled,
  busy,
  title,
  onOpen,
  onChange,
}: {
  label: string;
  icon?: React.ReactNode;
  value: string;
  options: Pick<MenuAction, "id" | "label" | "icon" | "title">[];
  defaultLabel?: string;
  effectiveLabel?: string | null;
  disabled?: boolean;
  busy: boolean;
  title?: string;
  onOpen?: () => void;
  onChange: (value: string) => void;
}) {
  const selected = options.find((option) => option.id === value);
  const display = value ? selected?.label ?? value : effectiveLabel || defaultLabel;
  // Older threads may reference a model or effort no longer advertised by Codex.
  const choices = value && !selected ? [{ id: value, label: value }, ...options] : options;
  const items = defaultLabel ? [{ id: "", label: defaultLabel }, ...choices] : choices;

  return (
    <DropdownMenu
      label={label}
      onOpen={onOpen}
      selectedId={value}
      items={items.map((item, index) => ({
        ...item,
        disabled,
        separatorBefore: Boolean(defaultLabel) && index === 1,
        onSelect: () => {
          if (item.id !== value) onChange(item.id);
        },
      }))}
      trigger={
        <button
          type="button"
          title={title}
          aria-label={`${label}, ${display}`}
          disabled={disabled}
          aria-disabled={busy || undefined}
          className="group inline-flex h-8 min-w-0 max-w-44 items-center gap-1.5 rounded-lg px-2 text-xs font-medium text-ink-soft transition-colors enabled:hover:bg-panel-2 enabled:hover:text-ink disabled:text-muted aria-disabled:cursor-wait aria-expanded:bg-panel-2 aria-expanded:text-ink max-lg:gap-1 max-lg:px-1"
        >
          {icon}
          <span className="min-w-0 truncate">{display}</span>
          {!disabled && (
            <ChevronDown className="size-3.5 shrink-0 text-muted group-aria-expanded:rotate-180" aria-hidden="true" />
          )}
        </button>
      }
    />
  );
}
