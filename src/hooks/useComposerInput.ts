import { useEffect, useMemo, useSyncExternalStore } from "react";
import { type QueryClient, useQuery, useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { errorMessage, normalizeError } from "../lib/errors";
import type { Attachment, ConversationTarget, Draft, DraftInput as Input, DraftOptions, RelayIpc } from "../lib/ipc";
import { targetKey } from "../lib/conversations";
import { queryKeys, waitForSettings } from "../lib/queries";
import { flushReadings } from "../stores/reading";
import { useAppStore } from "../stores/appStore";
import type { Destination } from "../stores/navigation";

type Upload = Promise<{ attachments: Attachment[]; error: unknown }>;
type Write = (input: Input, displaced: Input[]) => Promise<boolean>;
type Edit = Partial<Omit<Input, "options">> & { options?: Partial<DraftOptions> };
type Attempt = {
  input: Input;
  visit: Destination | null;
  receipt: "none" | "checking" | "consumed";
  savedReplacement: boolean;
};
type Recovery = { kind: "restored"; input: Input } | { kind: "empty" | "stale" | "unreadable" };
const draftDefaults: DraftOptions = { model: null, thinking: null, approvalPreset: null, planMode: false };
const empty: Input = { text: "", attachments: [] };

function hasContent(input: Input) {
  return input.text.trim().length > 0 || input.attachments.length > 0 || !!input.references?.length;
}

function sameMessage(a: Input, b: Input) {
  return a.text === b.text && JSON.stringify(a.attachments) === JSON.stringify(b.attachments)
    && JSON.stringify(a.references ?? []) === JSON.stringify(b.references ?? []);
}

// Back restores the original visit. New thread creates a different one,
// even when the editor stays mounted with the same text and ID.
function matchesAttempt(attempt: Attempt, input: Input) {
  return attempt.visit === useAppStore.getState().destination
    && (!input.submissionId || input.submissionId === attempt.input.submissionId)
    && sameMessage(attempt.input, input);
}

function draftTransition(
  previous: Input | null,
  next: Input,
  submitting: Input | null,
  attaching: boolean,
) {
  if (!hasContent(next)) {
    if (!previous || !hasContent(previous)) return "local";
    return attaching ? "awaitPaste" : "clear";
  }
  // The next draft must not inherit permissions from a message being sent.
  if (previous === submitting && submitting && next !== submitting) return "newDraft";
  return "save";
}

// A draft can have successive editors while a save or first turn is in flight.
// The input object identifies a revision, including an explicit empty edit.
class ComposerInput {
  constructor(private readonly key: string) {}
  private state: {
    value: Input | null;
    busy: "attach" | "send" | "load" | null;
    inputError: unknown;
  } = { value: null, busy: null, inputError: null };
  private loading: Promise<void> | null = null;
  private pendingAttachments: Attachment[] = [];
  private readFailed = false;
  private attaching: Promise<void> | null = null;
  private dirty = false;
  private failedWrite?: () => Promise<boolean>;
  private submitting: Input | null = null;
  private displaced = new Set<Input>();
  private attempt: Attempt | null = null;
  private pendingOptions?: Partial<DraftOptions>;
  private hasHeld = false;
  private revisions = new WeakMap<Input, number>();
  private listeners = new Set<() => void>();
  private writes = Promise.resolve();
  private pending?: () => void;
  private timer?: ReturnType<typeof setTimeout>;

  snapshot = () => this.state;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
      if (!this.listeners.size && !this.dirty && !this.state.busy) this.publish(null, false);
    };
  };

  private publish(input: Input | null, dirty: boolean, inputError = this.state.inputError) {
    this.dirty = dirty;
    if (input) useAppStore.getState().setDraftPresent(this.key, this.hasHeld || hasContent(input));
    const busy = this.submitting ? "send" : this.attaching ? "attach" : this.loading ? "load" : null;
    if ((busy === "send") !== (this.state.busy === "send")) {
      const submittingTargets = new Set(useAppStore.getState().submittingTargets);
      if (busy === "send") submittingTargets.add(this.key);
      else submittingTargets.delete(this.key);
      useAppStore.setState({ submittingTargets });
    }
    // A pending attachment still needs the latest text, even if its save
    // finished after the last editor unmounted.
    const value = dirty || busy || this.listeners.size ? input : null;
    this.state = { value, busy, inputError };
    for (const listener of this.listeners) listener();
  }

  setHeld(present: boolean, input: Input) {
    if (this.hasHeld === present) return;
    this.hasHeld = present;
    useAppStore.getState().setDraftPresent(this.key, present || hasContent(this.state.value ?? input));
  }

  dismissInputError = () => {
    if (this.state.inputError) this.publish(this.state.value, this.dirty, null);
  };

  revision(input: Input) {
    return this.revisions.get(input);
  }

  saved(input: Input, revision: number) {
    this.revisions.set(input, revision);
  }

  // Applying a preset or detaching an empty session can change the stored
  // permissions without changing the editor revision. Never overwrite an edit.
  reconcile(draft: Draft | null, refreshed = false) {
    const { value, busy } = this.state;
    const attempt = this.attempt;
    if (busy || this.dirty || attempt?.receipt === "consumed") return;
    // The cache can still contain the pre-send save, with exactly the same
    // revision and submission ID. Only a successful read can settle a receipt.
    if (attempt?.receipt === "checking") {
      if (!refreshed) return;
      if (!draft) {
        attempt.receipt = "consumed";
        this.readFailed = false;
        return;
      }
    }
    if (!value?.submissionId || !draft || draft.revision !== this.revisions.get(value)
      || draft.input.submissionId !== value.submissionId) return;
    this.readFailed = false;
    this.saved(draft.input, draft.revision);
    if (attempt && value === attempt.input) {
      attempt.input = draft.input;
      attempt.receipt = "none";
    }
    if (value !== draft.input) this.publish(draft.input, false);
  }

  load(loaded: Draft | null | undefined, read: () => Promise<Draft | null>, write: Write, pasteFirst = false) {
    if (this.loading || (!this.readFailed && this.state.value)) return;
    if (loaded !== undefined && !this.readFailed) {
      if (loaded) {
        this.saved(loaded.input, loaded.revision);
        this.publish(loaded.input, false);
      }
      return;
    }
    // Until the initial read finishes only text is editable. Hold writes
    // and image batches so that placeholder attachments never reach disk.
    const retryingRead = this.readFailed;
    this.loading = read().then((draft) => {
      this.readFailed = false;
      this.loading = null;
      if (draft) this.saved(draft.input, draft.revision);
      const attempt = this.attempt;
      const retry = attempt?.input.submissionId && attempt.input.submissionId === this.state.value?.submissionId
        ? attempt : null;
      const stored = draft?.input ?? retry?.input ?? empty;
      // Back can remount an empty editor while the receipt is still pending.
      // reuseReceipt checks the original visit before reusing an ID.
      if (attempt && (attempt.receipt === "checking" || (retry && draft))) {
        attempt.receipt = draft ? "none" : "consumed";
      }
      const overrides = this.pendingOptions;
      this.pendingOptions = undefined;
      if (this.dirty || this.pendingAttachments.length) {
        const pending = this.state.value;
        const pasted = this.pendingAttachments;
        this.pendingAttachments = [];
        // Clearing a temporary edit must not erase a draft the user never saw.
        const edit = pending && (retry || hasContent(pending)) ? pending : null;
        if (draft && !edit && !pasted.length) {
          this.publish(stored, false);
          return;
        }
        const replaced = draft && !retry && edit && !sameMessage(edit, stored);
        if (replaced) this.displaced.add(stored);
        // A paste alone appends. Project drafts also keep existing attachments
        // and options when typing accompanies a paste or retries a failed read.
        const append = draft?.target.kind === "newProject" && (pasteFirst || retryingRead);
        const base = replaced && !append && edit ? edit : stored;
        // Keep explicit edits, including removals. Copying the whole options
        // object could replay an approval already consumed by the backend.
        const files = retry && edit ? edit.attachments : base.attachments;
        this.editDraft(stored, {
          ...base,
          ...(overrides && { options: { ...draftDefaults, ...base.options, ...overrides } }),
          text: edit?.text ?? stored.text,
          selection: edit ? edit.selection : stored.selection,
          attachments: [...files, ...pasted],
          references: edit ? edit.references : stored.references,
        }, write);
        if (!this.listeners.size) this.flush();
      } else {
        if (retry) retry.input = stored;
        this.publish(stored, false);
      }
    }, (error) => {
      // The text is still a partial edit. Retry on the next interaction
      // before allowing it to replace a draft we could not read.
      this.readFailed = true;
      this.loading = null;
      this.publish(this.state.value, this.dirty, error);
    });
    this.publish(this.state.value, this.dirty);
  }

  attach(base: Input, files: Upload, write: Write) {
    // Start all saves immediately. Apply batches in paste order to the current
    // revision, and keep the delivery guard until every file has settled.
    const saves = files.catch((error: unknown) => ({ attachments: [], error }));
    const batch = Promise.all([this.attaching, this.loading, saves]).then(([, , { attachments, error }]) => {
      // An upload can finish before, during, or after the retry. Keep
      // successful attachments in input order until we have a complete draft.
      if (this.readFailed || this.loading) {
        this.pendingAttachments.push(...attachments);
      } else if (attachments.length) {
        const latest = this.state.value ?? base;
        this.edit({ ...latest, attachments: [...latest.attachments, ...attachments] }, write);
        if (!this.listeners.size) this.flush();
      }
      if (error) this.publish(this.state.value, this.dirty, error);
    }).finally(() => {
      if (this.attaching === batch) {
        this.attaching = null;
        this.publish(this.state.value, this.dirty);
      }
    });
    this.attaching = batch;
    this.publish(this.state.value, this.dirty, null);
  }

  // Reusing a receipt depends on the message, not the caret or an intervening autosave.
  private reuseReceipt(input: Input, write: Write) {
    const attempt = this.attempt;
    if (!attempt || attempt.receipt !== "consumed" || this.submitting || !matchesAttempt(attempt, input)) return false;
    const revision = this.revisions.get(attempt.input);
    if (revision == null) return false;
    clearTimeout(this.timer);
    this.pending = undefined;
    // Undo can race the write for the replaced text. Clear only that local
    // replacement, in write order, so it cannot reappear after a restart.
    this.writes = this.writes.then(async () => {
      if (attempt.savedReplacement || this.failedWrite) await this.persist(empty, write);
    });
    const next = { ...input, submissionId: attempt.input.submissionId };
    this.saved(next, revision);
    attempt.input = next;
    this.publish(next, false);
    return true;
  }

  changedMessage(input: Input) {
    const sent = this.attempt?.input;
    return sent != null && sent.submissionId === input.submissionId && !sameMessage(sent, input);
  }

  patch(previous: Input, change: Edit, write: Write) {
    if (previous === this.submitting && !("text" in change || "attachments" in change || "references" in change)) return;
    const { options, ...fields } = change;
    const next = { ...previous, ...fields };
    if (previous.startGoal && !sameMessage(previous, next) && !fields.startGoal) delete next.startGoal;
    if (options) {
      // Only independent submissions have an ID. A reset there is a
      // one-time instruction, distinct from inheriting the session preset.
      const selected = previous.submissionId && options.approvalPreset === null
        ? { ...options, approvalPreset: "appDefault" as const } : options;
      if (this.loading) this.pendingOptions = { ...this.pendingOptions, ...selected };
      next.options = { ...draftDefaults, ...previous.options, ...selected };
    }
    this.edit(next, write);
  }

  edit(input: Input, write: Write) {
    if (this.loading) {
      this.publish(input, true);
      return;
    }
    this.editDraft(this.state.value, input, write);
  }

  private editDraft(previous: Input | null, input: Input, write: Write) {
    if (this.reuseReceipt(input, write)) return;
    if (this.attempt?.receipt === "consumed" && this.attempt.input.submissionId === input.submissionId) {
      input = { ...input, submissionId: undefined };
    }
    switch (draftTransition(previous, input, this.submitting, !!this.attaching)) {
      case "local":
        this.publish(input, false);
        return;
      case "awaitPaste":
        this.publish(input, true);
        void this.attaching?.then(() => {
          const latest = this.state.value;
          if (latest && !hasContent(latest)) this.editDraft(previous, latest, write);
          if (!this.listeners.size) this.flush();
        });
        return;
      case "clear":
      case "newDraft":
        if (previous && previous === this.submitting) {
          // Protect this submission after its own save has finished, even
          // when that save failed before SQLite allocated a revision.
          this.writes = this.writes.then(() => { this.displaced.add(previous); });
        }
        input = {
          text: input.text, attachments: input.attachments, selection: input.selection,
          ...(previous !== this.submitting && input.options?.planMode
            ? { options: { ...draftDefaults, planMode: true } } : {}),
          // An edit during delivery starts another message. Only explicit
          // reference changes belong to that new draft.
          references: previous === this.submitting && input.references === previous?.references
            ? undefined : input.references,
        };
        break;
    }
    this.publish(input, true);
    clearTimeout(this.timer);
    this.pending = () => {
      this.writes = this.writes.then(async () => {
        const saved = await this.persist(input, write);
        if (saved && input === this.state.value && input !== this.submitting) this.publish(input, false);
      });
    };
    this.timer = setTimeout(this.flush, 350);
  }

  flush = () => {
    clearTimeout(this.timer);
    this.pending?.();
    this.pending = undefined;
  };

  private async persist(input: Input, write: Write) {
    // Serialize the backup with the first edit that supersedes this send.
    // A failed backup must block that edit from replacing the only copy.
    const displaced = [...this.displaced];
    const saved = await write(input, displaced);
    if (saved && this.attempt && !input.submissionId) {
      this.attempt.savedReplacement = hasContent(input);
    }
    if (saved) displaced.forEach((prior) => this.displaced.delete(prior));
    this.failedWrite = saved ? undefined : () => this.persist(input, write);
    return saved;
  }

  // A save can finish while another editor is still waiting. Return a
  // checkpoint so quit can drain changes across every target as a group.
  async settle() {
    await Promise.all([this.loading, this.attaching]);
    this.flush();
    let checkpoint = this.writes;
    await checkpoint;
    if (this.writes === checkpoint && !this.pending && this.failedWrite) {
      const retry = this.failedWrite;
      this.writes = this.writes.then(async () => { await retry(); });
      checkpoint = this.writes;
      await checkpoint;
    }
    if (this.writes === checkpoint && !this.pending && (this.failedWrite || (this.readFailed && (this.dirty || this.pendingAttachments.length)))) {
      throw { code: "draft.unsaved", message: "Could not save the draft" };
    }
    return () => !this.loading && !this.attaching && !this.pending && this.writes === checkpoint;
  }

  settleReceipt(revision: number) {
    const { value, busy } = this.state;
    if (busy || this.dirty || !value || this.revision(value) !== revision) return;
    this.attempt = null;
    this.displaced.delete(value);
    this.publish(empty, false, null);
  }

  clearIfCurrent(input: Input) {
    if (this.state.value !== input) return false;
    this.failedWrite = undefined;
    this.publish(empty, false);
    return true;
  }

  async submit(
    input: Input,
    start: (value: Input, revision: number) => Promise<unknown>,
    write: Write,
    independent?: Input,
    recover?: (value: Input) => Promise<Recovery>,
  ) {
    if (this.state.busy || (this.state.value && input !== this.state.value)) return false;
    const visit = useAppStore.getState().destination;
    clearTimeout(this.timer);
    this.pending = undefined;
    // New thread can change the visit without unmounting this editor or
    // editing the message. Never send an accepted ID from a previous visit.
    const prior = this.attempt;
    const newVisit = prior?.receipt === "consumed" && prior.visit !== visit
      && prior.input.submissionId === input.submissionId;
    if (independent && (input !== prior?.input || newVisit)) {
      input = { ...independent, submissionId: newVisit ? crypto.randomUUID() : input.submissionId ?? crypto.randomUUID() };
    }
    // Persist the exact revision before delivery. Later edits wait for the
    // save, never for Codex. A lost independent receipt must not be rewritten.
    if (input !== prior?.input) {
      const submitted = input;
      this.writes = this.writes.then(async () => {
        // Blur on the Send button may already have queued this exact save.
        if (!this.revisions.has(submitted)) await this.persist(submitted, write);
      });
    }
    this.submitting = input;
    this.publish(input, true, null);
    const pending = this.writes;
    await pending;
    try {
      const revision = this.revisions.get(input);
      if (this.failedWrite || revision == null) {
        this.publish(this.state.value, true, { code: "draft.unsaved", message: "Could not save the draft" });
        return false;
      }
      // The backend may already have accepted and cleared this exact draft
      // when a reply is lost. Query its receipt without rewriting the draft.
      if (independent) {
        this.attempt = { input, visit, savedReplacement: false, receipt: "none" };
      }
      await start(input, revision);
      this.attempt = null;
      this.displaced.delete(input);
      return this.clearIfCurrent(input);
    } catch (error) {
      const attempt = this.attempt;
      if (independent && recover && attempt?.input === input) {
        // A rejected turn can still commit a one-time permission edit. Reuse
        // the exact stored input without replaying that edit on the next send.
        const result = await recover(input).catch(() => ({ kind: "unreadable" as const }));
        const code = normalizeError(error).code;
        const uncertain = code === "thread.delivery_uncertain" || code === "thread.start_uncertain";
        const current = this.state.value;
        // The read describes the submitted message even if the user edited
        // and undid a change before the error or during the read.
        if (result.kind === "empty" && !uncertain) {
          attempt.receipt = "consumed";
          this.displaced.delete(input);
          if (current && current !== input) {
            this.submitting = null;
            this.reuseReceipt(current, write);
          }
        }
        // A failed read cannot confirm delivery. If the user already undid
        // the edit, keep the original ID pending a fresh read instead of
        // saving the same message as a replacement. Respect intervening writes.
        const writes = this.writes;
        const pendingEdit = this.pending;
        const revision = this.revisions.get(input);
        const undo = result.kind === "unreadable" && !uncertain && current && current !== input
          && pendingEdit && matchesAttempt(attempt, current);
        if (undo) await writes;
        let resume = current === input;
        if (undo && current && current === this.state.value && this.pending === pendingEdit && this.writes === writes
          && !this.failedWrite && !attempt.savedReplacement && revision != null && matchesAttempt(attempt, current)) {
          clearTimeout(this.timer);
          this.pending = undefined;
          this.displaced.delete(input);
          attempt.input = { ...input, selection: current.selection };
          this.saved(attempt.input, revision);
          resume = true;
        }
        if (resume) {
          if (result.kind === "unreadable") {
            this.readFailed = true;
            if (!uncertain) attempt.receipt = "checking";
          } else if (result.kind === "restored") attempt.input = result.input;
          this.publish(attempt.input, false, error);
          return false;
        }
      } else if (this.state.value === input) {
        // The submitted snapshot is already durable, including on uncertain delivery.
        this.publish(input, false, error);
      }
      this.publish(this.state.value, this.dirty, error);
      return false;
    } finally {
      this.submitting = null;
      this.publish(this.state.value, this.dirty);
    }
  }
}

const editors = new WeakMap<RelayIpc, Map<string, ComposerInput>>();

// Removing a registration invalidates its draft target. Finish saves and
// pending pastes while it is still addressable, including unmounted editors.
export async function flushTarget(ipc: RelayIpc, target: ConversationTarget) {
  const editor = editors.get(ipc)?.get(targetKey(target));
  if (!editor) return;
  for (;;) {
    const settled = await editor.settle();
    if (settled()) return;
  }
}

export async function flushWorkspace(ipc: RelayIpc, queryClient: QueryClient) {
  for (;;) {
    const drafts = editors.get(ipc);
    const checkpoints = await Promise.all(Array.from(drafts?.values() ?? [], (editor) => editor.settle()));
    await waitForSettings(queryClient);
    await flushReadings(ipc);
    if (checkpoints.length === (editors.get(ipc)?.size ?? 0) && checkpoints.every((current) => current())) return;
  }
}

function draftEditor(ipc: RelayIpc, key: string) {
  let drafts = editors.get(ipc);
  if (!drafts) {
    drafts = new Map();
    editors.set(ipc, drafts);
  }
  let draft = drafts.get(key);
  if (!draft) {
    draft = new ComposerInput(key);
    drafts.set(key, draft);
  }
  return draft;
}

export function useComposerInput(
  ipc: RelayIpc,
  target: ConversationTarget,
  draft: Draft | null,
) {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const key = targetKey(target);
  const editor = useMemo(() => draftEditor(ipc, key), [ipc, key]);
  const state = useSyncExternalStore(editor.subscribe, editor.snapshot);
  const heldKey = queryKeys.heldDrafts(target);
  const held = useQuery({
    queryKey: heldKey, queryFn: () => ipc.draftsHeld(target), enabled: state.busy !== "send",
  });
  const refreshHeld = () => {
    void queryClient.invalidateQueries({ queryKey: heldKey });
    void queryClient.invalidateQueries({ queryKey: queryKeys.draftTargets });
  };
  const value = state.value ?? draft?.input ?? empty;

  useEffect(() => {
    if (held.data) editor.setHeld(held.data.length > 0, value);
  }, [editor, held.data, value]);

  useEffect(() => {
    if (target.kind === "newIndependent") editor.reconcile(draft);
  }, [draft, editor, target.kind]);

  useEffect(() => {
    const { flush } = editor;
    const onVisibilityChange = () => {
      if (document.visibilityState === "hidden") flush();
    };
    window.addEventListener("blur", flush);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      window.removeEventListener("blur", flush);
      document.removeEventListener("visibilitychange", onVisibilityChange);
      flush();
    };
  }, [editor]);

  function cache(saved: Draft | null) {
    const queryKey = queryKeys.draft(target);
    void queryClient.cancelQueries({ queryKey });
    queryClient.setQueryData(queryKey, saved);
  }

  async function save(input: Input) {
    const saved = await ipc.draftsSave(target, input);
    if (targetKey(saved.target) !== key) throw { code: "draft.unsaved", message: "Wrong draft target" };
    editor.saved(input, saved.revision);
    return saved;
  }

  const write: Write = async (input, displaced) => {
    try {
      for (const prior of displaced) {
        // Retry only persistence. Delivery never runs from an autosave or
        // shutdown flush, even if the first save never returned a revision.
        const revision = editor.revision(prior) ?? (await save(prior)).revision;
        await ipc.draftsHold(target, revision);
      }
      if (hasContent(input)) {
        cache(await save(input));
      } else {
        await ipc.draftsClear(target);
        cache(null);
      }
      return true;
    } catch (error) {
      // An edit after a lost success reply starts a fresh draft. Never
      // turn a retry of the original message into a new submission.
      if (input.submissionId && normalizeError(error).code === "thread.already_sent") {
        const current = editor.snapshot();
        if (current.value === input && current.busy !== "send" && editor.changedMessage(input)) {
          editor.edit({ ...input, submissionId: undefined }, write);
          return true;
        }
      }
      // A failed revision stays available when the user returns to the project.
      useAppStore.getState().showToast(errorMessage(error, t), "error");
      return false;
    } finally {
      if (displaced.length || queryClient.getQueriesData<unknown[]>({
        queryKey: ["delivery-receipts", target],
      }).some(([, receipts]) => receipts?.length)) refreshHeld();
    }
  };

  function loadInitialDraft(pasteFirst = false) {
    const queryKey = queryKeys.draft(target);
    const initial = queryClient.getQueryState<Draft | null>(queryKey);
    const loaded = draft ?? (initial ? initial.data : null);
    editor.load(loaded, () => queryClient.fetchQuery({
      queryKey,
      staleTime: 0,
      queryFn: () => ipc.draftsGet(target),
    }), write, pasteFirst);
  }

  function edit(change: Edit | ((input: Input) => Edit)) {
    loadInitialDraft();
    const previous = editor.snapshot().value ?? value;
    const patch = typeof change === "function" ? change(previous) : change;
    editor.patch(previous, patch, write);
  }

  function attach(files: Upload) {
    loadInitialDraft(true);
    editor.attach(value, files, write);
  }

  // A delayed slash command must not consume the user's next edit. Consume
  // just the command while retaining selected options, references and files.
  function replaceCommand(text: string, options?: Partial<DraftOptions>, startGoal?: boolean) {
    loadInitialDraft();
    if (editor.snapshot().value !== value) return false;
    edit({ text, selection: undefined, options, ...(startGoal && { startGoal }) });
    const preserved = { ...value.options, ...options };
    if (!text && Object.keys(preserved).length) edit({ options: preserved });
    return true;
  }

  async function submit(payload: Input, start: (input: Input, revision: number) => Promise<unknown>, command = false) {
    loadInitialDraft();
    const independent = target.kind === "newIndependent";
    let submittedValue = value;
    if (command) {
      if (!replaceCommand(payload.text, payload.options, payload.startGoal)) return false;
      submittedValue = editor.snapshot().value!;
    }
    const cleared = await editor.submit(
      submittedValue, (input, revision) => start(independent ? input : payload, revision), write, independent ? payload : undefined,
      async (submitted): Promise<Recovery> => {
        const revision = queryClient.getQueryData<Draft>(queryKeys.draft(target))?.revision;
        const saved = await ipc.draftsGet(target);
        if (!saved) return { kind: "empty" };
        if (saved.revision !== revision || saved.input.submissionId !== submitted.submissionId
          || editor.snapshot().value !== submitted) return { kind: "stale" };
        editor.saved(saved.input, saved.revision);
        cache(saved);
        return { kind: "restored", input: saved.input };
      },
    );
    if (independent) {
      void queryClient.invalidateQueries({ queryKey: queryKeys.location(target) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.codexDefaults });
      if (!cleared) {
        const queryKey = queryKeys.draft(target);
        void queryClient.invalidateQueries({ queryKey }).then(() => {
          const current = queryClient.getQueryState<Draft | null>(queryKey);
          if (current?.status === "success" && current.data !== undefined
            && !current.isInvalidated && current.fetchStatus === "idle") {
            editor.reconcile(current.data, true);
          }
        });
      }
    }
    if (!cleared) void queryClient.invalidateQueries({ queryKey: ["delivery-receipts", target] });
    if (editor.snapshot().value !== value && !cleared) refreshHeld();
    if (cleared) cache(null);
    return cleared;
  }

  async function discardHeld(revision: number) {
    await ipc.draftsDiscardHeld(target, revision);
    refreshHeld();
  }

  async function restoreHeld(row: Draft) {
    if (state.busy || hasContent(value) || editor.snapshot() !== state) return;
    editor.edit(row.input, write);
    const settled = await editor.settle();
    if (settled() && editor.snapshot().value === row.input) await discardHeld(row.revision);
  }

  return {
    held: state.busy === "send" ? [] : (held.data ?? []).filter((row) => row.revision !== draft?.revision),
    restoreHeld,
    discardHeld,
    settleReceipt: (revision: number) => {
      editor.settleReceipt(revision);
      if (queryClient.getQueryData<Draft | null>(queryKeys.draft(target))?.revision === revision) cache(null);
      refreshHeld();
    },
    value,
    edit,
    replaceCommand,
    busy: state.busy,
    attach,
    inputError: state.inputError ? errorMessage(state.inputError, t) : null,
    dismissInputError: editor.dismissInputError,
    flush: editor.flush,
    submit,
  };
}
