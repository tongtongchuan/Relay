import { useImperativeHandle, type Ref, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useIsFetching, useQueryClient } from "@tanstack/react-query";
import {
  ChevronDown,
  CornerDownRight,
  ImagePlus,
  Files,
  Folder,
  ListPlus,
  ArrowUp,
  ChartNoAxesColumnIncreasing,
  ListChecks,
  Paperclip,
  Quote,
  ShieldCheck,
  Square,
  Target,
  X,
} from "lucide-react";

import { targetKey } from "../lib/conversations";
import { ComposerSuggestions } from "./ComposerSuggestions";
import { CommandPanel, type Panel } from "./CommandPanel";
import { parseCommand } from "../lib/composerCommands";
import { useComposerCompletion } from "../hooks/useComposerCompletion";
import { useComposerInteraction } from "../hooks/useComposerInteraction";
import { useFileDrop } from "../hooks/useFileDrop";
import { isImageAttachment } from "../lib/localFiles";
import { LocalImage } from "./LocalImage";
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
  ModelInfo,
  QueuedMessage,
  ReferenceSnapshot,
  TextSelection,
  ThreadSnapshot,
} from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { DeliveryRecovery, QueueControls } from "./DeliveryStatus";
import { isThreadBusy } from "../stores/threadStore";
import { ReferenceCards, ReferencePicker, ReferencePreview } from "./References";
import { Button } from "./ui/Button";
import { DropdownMenu, type MenuAction } from "./ui/Menu";
import { Spinner } from "./ui/Status";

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
  appendMessage: (message: DraftInput) => void;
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
  const queryClient = useQueryClient();
  const isDraft = snapshot == null;
  const draftLoading = isDraft && draft === undefined;
  const models = knownModels ?? noModels;
  const input = useComposerInteraction(target, snapshot, draft ?? null, archived);
  const { text, attachments } = input.value;
  const options = snapshot?.options ?? input.value.options;
  const {
    running, busyAction, deliveryBusy, inlineError, dismissError, removingQueueId, removeQueueItem,
    addFiles, pasteImages, removeAttachment, changeOptions, changeGoal, stopTurn,
  } = input;
  const [panel, setPanel] = useState<Panel | null>(null);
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
  const completion = useComposerCompletion(target, folderRevision, canSearch,
    target.kind === "newProject" || snapshot?.projectId != null, multiRoot, (insertion, start, end) => {
      const suffix = text.slice(end);
      const prefix = text.slice(0, start) + insertion + (suffix.startsWith(" ") ? "" : " ");
      const caret = prefix.length;
      input.edit({ text: prefix + suffix, selection: suffix ? { anchor: caret, focus: caret } : undefined });
      textareaRef.current?.focus();
    });
  const updateMentionFromCaret = completion.update;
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
  useImperativeHandle(ref, () => ({
    addReference: (row) => addReferences([row]),
    appendMessage(message) {
      if (referenceDisabled || fetchingDraft) {
        input.showError(t("reference.draftBusy"));
        return;
      }
      input.dismissError();
      input.edit((value) => ({
        text: [value.text, message.text].filter(Boolean).join("\n\n"),
        attachments: [...value.attachments, ...message.attachments],
        references: [...(value.references ?? []), ...(message.references ?? [])],
        selection: undefined,
      }));
      textareaRef.current?.focus({ preventScroll: true });
    },
  }));
  // Codex would drop images for a text-only model without a word.
  const modelPending = !knownModels || (!options?.model && defaultsPending);
  const textOnly = !modelPending && supportsImages === false;
  const holdsImages = attachments.some(isImageAttachment) && (modelPending || textOnly);
  // A turn at work keeps its model. Only the backend knows whether that one reads images.
  const canAddImages = running || !textOnly;
  const dropRef = useRef<HTMLDivElement>(null);
  const dropping = useFileDrop(dropRef, !archived && (!busyAction || busyAction === "attach" || busyAction === "load"),
    (paths) => addFiles({ kind: "drop", paths }, canAddImages));
  const queueNote = (item: QueuedMessage) => {
    if (item.deliveryUncertain || !item.attachments.some(isImageAttachment)) return null;
    const paused = item.pause?.type === "images" && (!supportsImages || !running);
    return textOnly || paused ? "composer.queueNeedsImages" : null;
  };
  const queueHint = (item: QueuedMessage) => {
    const note = queueNote(item);
    return item.deliveryUncertain ? "composer.uncertainHint" : note ? `${note}Hint` : "composer.queueHint";
  };

  const command = parseCommand(text);

  const submit = async (intent?: "send" | "queue" | "steer") => {
    if (archived || draftLoading) return;
    if (!command || command.name === "compact") {
      if (planBlocked || retryBlocked || (holdsImages && intent !== "steer")) return;
      if (await input.submit(intent, deliveryOptions)) completion.close();
      return;
    }
    completion.close();
    dismissError();
    const { name, argument, tail } = command;
    const reject = (key = "command.unavailable") => input.showError(t(key));
    if (deliveryBusy) return reject();
    if (argument && name !== "goal" && name !== "plan") return reject("command.arguments");
    if (name === "plan") {
      const toggle = !argument || tail.startsWith("\n");
      const nextMode = toggle ? !planMode : true;
      if (optionsLocked) return reject();
      if (nextMode && !planAvailable) return reject("composer.planUnavailable");
      if (!toggle && (retryBlocked || holdsImages)) return reject();
      if (snapshot && planMode !== nextMode && !await changeOptions({ planMode: nextMode })) return;
      if (toggle) {
        input.replaceCommand(tail.startsWith("\n") ? tail.slice(1) : "", snapshot ? undefined : { planMode: nextMode });
      } else {
        await input.submit("send", { model: null, thinking: null, approvalPreset: null,
          ...deliveryOptions, planMode: true }, { text: argument });
      }
      return;
    }
    if (name === "goal" && argument) {
      if (["pause", "resume", "clear", "edit"].includes(argument)) {
        if (!snapshot?.goal) return reject("command.noGoal");
        if (argument === "edit") {
          input.replaceCommand("/goal " + snapshot.goal.objective);
          textareaRef.current?.focus();
          return;
        }
        const ok = argument === "clear" ? await changeGoal("") : await input.pauseGoal(argument === "pause");
        if (ok) input.replaceCommand("");
      } else if (snapshot) {
        if (await changeGoal(argument)) input.replaceCommand("");
      } else if (retryBlocked || planBlocked || attachments.length || references.length) {
        reject("command.goalDraft");
      } else {
        await input.submit("send", deliveryOptions, { text: argument, goal: true });
      }
      return;
    }
    if (name === "new") {
      input.replaceCommand("");
      input.flush();
      input.newThread();
      return;
    }
    if (name === "fork") {
      if (!snapshot || optionsLocked) return reject();
      if (await input.fork()) { input.replaceCommand(""); input.flush(); }
      return;
    }
    if ((name === "model" || name === "permissions") && optionsLocked) return reject();
    input.replaceCommand("");
    setPanel(name);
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

  const onTextareaKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const native = event.nativeEvent as unknown as { isComposing?: boolean; keyCode?: number };
    if (composing.current || native.isComposing || event.keyCode === 229) return;

    if (completion.handleKey(event)) {
      event.preventDefault();
      return;
    }
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    void submit(running && (event.metaKey || event.ctrlKey) ? "steer" : "send");
  };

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

  const approvalControl = (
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
  );
  const modelControls = (
    <>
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
    </>
  );

  return (
    <div className="thread-column shrink-0 space-y-2 pt-2 pb-6">
      {picker && <ReferencePicker target={destination} onClose={() => setPicker(false)} onAdd={addReferences} />}
      {preview && <ReferencePreview input={preview} onClose={() => setPreview(undefined)} />}
      {panel && <CommandPanel panel={panel} target={target} goal={snapshot?.goal?.objective}
        onSelect={(skill) => {
          input.edit(({ text }) => ({ text: text + (text ? " " : "") + "$" + skill + " " }));
          setPanel(null);
        }} onClose={() => setPanel(null)}>
        {panel === "permissions" && approvalControl}
        {panel === "model" && <div className="flex flex-wrap gap-2">{modelControls}</div>}
      </CommandPanel>}
      {snapshot?.goal && (
        <div className="flex items-center gap-2 py-2 text-xs text-ink-soft">
          <Target className="h-3.5 w-3.5 shrink-0 text-accent" aria-label={t("composer.goal")} />
          <span className="truncate" title={snapshot.goal.objective}>{snapshot.goal.objective}</span>
        </div>
      )}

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
              {row.heldReceiptId ? (
                <span className="text-warning">{t("receipt.unknown")} · {row.heldReceiptId.slice(0, 8)}</span>
              ) : <>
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
              </>}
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
        ref={dropRef}
        className={cn(
          "composer-box relative rounded-[18px] border border-line-strong bg-canvas px-4 pb-3",
          archived && "opacity-80",
          dropping && "outline-2 outline-accent",
        )}
      >
        {dropping && <div className="pointer-events-none absolute inset-0 z-10 grid place-items-center rounded-[18px] bg-canvas/95 p-4 text-sm text-accent-ink">
          {t("file.hint")}
        </div>}
        <ComposerSuggestions menu={completion} />
        {planMode && <span className="mt-2 inline-flex items-center gap-1 rounded-md bg-accent-soft px-2 py-1 text-xs text-accent-ink">
          <ListChecks className="size-3.5" aria-hidden />{t("composer.planMode")}</span>}

        {!!references.length && <ReferenceCards references={references} target={destination} disabled={referenceDisabled}
          onPreview={() => setPreview({ text, attachments, references })}
          onRemove={(index) => {
            input.dismissError();
            input.edit({ references: references.filter((_, i) => index !== i) });
          }} />}

        {attachments.length > 0 ? (
          <div className="flex max-h-32 flex-wrap gap-1.5 overflow-y-auto pt-2.5">
            {attachments.map((attachment) => (
              <span
                key={attachment.id}
                title={attachment.path}
                className="inline-flex max-w-[220px] items-center gap-1.5 rounded-lg border border-line bg-panel-2/60 py-1 pl-2 pr-1 text-[11px] text-ink-soft"
              >
                {isImageAttachment(attachment)
                  ? <LocalImage target={target} path={attachment.path} label={attachment.name ?? undefined} thumbnail />
                  : attachment.mimeType === "inode/directory"
                    ? <Folder className="size-4 shrink-0 text-accent" aria-hidden />
                    : <Files className="size-4 shrink-0 text-accent" aria-hidden />}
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
            <DropdownMenu label={t("file.add")} items={[
              { id: "files", label: t("file.files"), icon: Files, onSelect: () => addFiles({ kind: "files" }, canAddImages) },
              { id: "folders", label: t("file.folders"), icon: Folder, onSelect: () => addFiles({ kind: "folders" }, canAddImages) },
            ]} trigger={
              <Button variant="ghost" size="icon" disabled={archived || busyAction !== null}
                title={t("file.hint")} aria-label={t("file.add")}>
                <Paperclip className="size-[17px]" aria-hidden />
              </Button>
            } />
            <Button
              variant="ghost"
              size="icon"
              disabled={archived || busyAction !== null || !canAddImages}
              title={t(canAddImages ? "composer.addImage" : "composer.noImages")}
              aria-label={t("composer.addImage")}
              onClick={() => addFiles({ kind: "images" }, canAddImages)}
            >
              <ImagePlus className="size-[17px]" aria-hidden="true" />
            </Button>
            <Button size="icon" variant="ghost" title={t("reference.pick")} aria-label={t("reference.pick")}
              disabled={referenceDisabled} onClick={() => setPicker(true)}>
              <Quote className="size-4" aria-hidden />
            </Button>
            {approvalControl}
          </div>

          <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-1 max-lg:gap-0">
            {modelControls}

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
                disabled={archived || deliveryBusy || !hasContent || (!command && (planBlocked || retryBlocked || holdsImages))}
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
