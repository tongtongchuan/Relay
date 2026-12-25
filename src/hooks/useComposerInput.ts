import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { errorMessage, normalizeError } from "../lib/errors";
import type { Attachment, ConversationTarget, Draft, DraftInput as Input, RelayIpc } from "../lib/ipc";
import { targetKey } from "../lib/conversations";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";

type Write = (input: Input) => Promise<boolean>;
const empty: Input = { text: "", attachments: [] };

function hasContent(input: Input) {
  return input.text.trim().length > 0 || input.attachments.length > 0 || !!input.references?.length;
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
  private state: {
    value: Input | null;
    busy: "attach" | "send" | "load" | null;
    inputError: unknown;
  } = { value: null, busy: null, inputError: null };
  private loading: Promise<void> | null = null;
  private pendingImages: Attachment[] = [];
  private readFailed = false;
  private attaching: Promise<void> | null = null;
  private dirty = false;
  private failedWrite?: () => Promise<boolean>;
  private submitting: Input | null = null;
  private lastAttempt: Input | null = null;
  private revision?: number;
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
    const busy = this.submitting ? "send" : this.attaching ? "attach" : this.loading ? "load" : null;
    // A pending attachment still needs the latest text, even if its save
    // finished after the last editor unmounted.
    const value = dirty || busy || this.listeners.size ? input : null;
    this.state = { value, busy, inputError };
    for (const listener of this.listeners) listener();
  }

  dismissInputError = () => {
    if (this.state.inputError) this.publish(this.state.value, this.dirty, null);
  };

  saved(input: Input, revision: number) {
    if (this.state.value === input) this.revision = revision;
  }

  // Applying a preset or detaching an empty session can change the stored
  // permissions without changing the editor revision. Never overwrite an edit.
  reconcile(draft: Draft | null) {
    const { value, busy } = this.state;
    if (busy || this.dirty || !value?.submissionId || !draft || draft.revision !== this.revision
      || draft.input.submissionId !== value.submissionId) return;
    this.readFailed = false;
    if (value === this.lastAttempt) this.lastAttempt = draft.input;
    if (value !== draft.input) this.publish(draft.input, false);
  }

  load(loaded: Draft | null | undefined, read: () => Promise<Draft | null>, write: Write) {
    if (this.loading || (!this.readFailed && this.state.value)) return;
    if (loaded !== undefined && !this.readFailed) {
      if (loaded) {
        this.revision = loaded.revision;
        this.publish(loaded.input, false);
      }
      return;
    }
    // Until the initial read finishes only text is editable. Hold writes
    // and image batches so that placeholder attachments never reach disk.
    this.loading = read().then((draft) => {
      this.readFailed = false;
      this.loading = null;
      this.revision = draft?.revision;
      const retry = this.lastAttempt?.submissionId && this.lastAttempt.submissionId === this.state.value?.submissionId;
      const stored = draft?.input ?? (retry ? this.lastAttempt : null) ?? empty;
      if (this.dirty || this.pendingImages.length) {
        const text = this.state.value?.text ?? stored.text;
        const attachments = [...stored.attachments, ...this.pendingImages];
        this.pendingImages = [];
        this.editDraft(stored, { ...stored, text, attachments }, write);
        if (!this.listeners.size) this.flush();
      } else {
        if (retry) this.lastAttempt = stored;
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

  attach(base: Input, files: Promise<Attachment | null>[], write?: Write) {
    // Start all saves immediately. Apply batches in paste order to the current
    // revision, and keep the delivery guard until every file has settled.
    const saves = Promise.allSettled(files);
    const batch = Promise.all([this.attaching, this.loading, saves]).then(([, , results]) => {
      const images = results.flatMap((result) =>
        result.status === "fulfilled" && result.value ? [result.value] : [],
      );
      // An upload can finish before, during, or after the retry. Keep
      // successful images in paste order until we have a complete draft.
      if (this.readFailed || this.loading) {
        this.pendingImages.push(...images);
      } else if (images.length) {
        const latest = this.state.value ?? base;
        this.edit({ ...latest, attachments: [...latest.attachments, ...images] }, write);
        if (!this.listeners.size) this.flush();
      }
      const failure = results.find((result) => result.status === "rejected");
      if (failure) this.publish(this.state.value, this.dirty, failure.reason);
    }).finally(() => {
      if (this.attaching === batch) {
        this.attaching = null;
        this.publish(this.state.value, this.dirty);
      }
    });
    this.attaching = batch;
    this.publish(this.state.value, this.dirty, null);
  }

  edit(input: Input, write?: Write) {
    if (!write || this.loading) {
      this.publish(input, true);
      return;
    }
    this.editDraft(this.state.value, input, write);
  }

  private editDraft(previous: Input | null, input: Input, write: Write) {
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
        input = { text: input.text, attachments: input.attachments };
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
    const saved = await write(input);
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
    if (this.writes === checkpoint && !this.pending && (this.failedWrite || (this.readFailed && this.dirty))) {
      throw { code: "draft.unsaved", message: "Could not save the draft" };
    }
    return () => !this.loading && !this.attaching && !this.pending && this.writes === checkpoint;
  }

  clearIfCurrent(input: Input) {
    if (this.state.value !== input) return false;
    this.failedWrite = undefined;
    this.publish(empty, false);
    return true;
  }

  async submit(
    input: Input,
    start: (value: Input) => Promise<unknown>,
    write: Write,
    independent?: Input,
    recover?: (value: Input) => Promise<Input | undefined>,
  ) {
    if (this.state.busy || (this.state.value && input !== this.state.value)) return false;
    clearTimeout(this.timer);
    this.pending = undefined;
    if (independent && input !== this.lastAttempt) {
      input = { ...independent, submissionId: input.submissionId ?? crypto.randomUUID() };
      // Persist the exact first message before crossing the process boundary.
      // New edits join the chain behind this save, never behind the turn.
      const submitted = input;
      this.writes = this.writes.then(async () => {
        await this.persist(submitted, write);
      });
    }
    this.submitting = input;
    this.publish(input, true, null);
    const pending = this.writes;
    await pending;
    try {
      if (independent && this.failedWrite) return false;
      // The backend may already have accepted and cleared this exact draft
      // when a reply is lost. Query its receipt without rewriting the draft.
      if (independent) this.lastAttempt = input;
      await start(input);
      this.lastAttempt = null;
      return this.clearIfCurrent(input);
    } catch (error) {
      if (independent && this.state.value === input) {
        // A rejected turn can still commit a one-time permission edit. Reuse
        // the exact stored input without replaying that edit on the next send.
        const restored = await recover?.(input).catch(() => {
          // Hold subsequent writes until the query refresh or a fresh read
          // tells us whether the backend consumed the submitted selection.
          if (this.state.value === input) this.readFailed = true;
          return undefined;
        });
        if (this.state.value === input) {
          this.lastAttempt = restored ?? input;
          this.publish(this.lastAttempt, false, error);
          return false;
        }
      } else if (this.state.value === input) {
        this.edit(input, write);
        this.flush();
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

export async function flushDrafts(ipc: RelayIpc) {
  const drafts = editors.get(ipc);
  if (!drafts) return;
  for (;;) {
    const checkpoints = await Promise.all(Array.from(drafts.values(), (editor) => editor.settle()));
    if (checkpoints.length === drafts.size && checkpoints.every((current) => current())) return;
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
    draft = new ComposerInput();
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
  // Existing thread restoration is handled separately from first-message drafts.
  const isDraft = target.kind !== "session";
  const key = targetKey(target);
  const editor = useMemo(
    () => isDraft ? draftEditor(ipc, key) : new ComposerInput(),
    [ipc, isDraft, key],
  );
  const state = useSyncExternalStore(editor.subscribe, editor.snapshot);
  const value = state.value ?? (isDraft ? draft?.input : null) ?? empty;

  useEffect(() => {
    if (target.kind === "newIndependent") editor.reconcile(draft);
  }, [draft, editor, target.kind]);

  useEffect(() => {
    if (!isDraft) return;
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
  }, [editor, isDraft]);

  function cache(saved: Draft | null) {
    const queryKey = queryKeys.draft(target);
    void queryClient.cancelQueries({ queryKey });
    queryClient.setQueryData(queryKey, saved);
  }

  const write: Write = async (input) => {
    try {
      if (hasContent(input)) {
        const saved = await ipc.draftsSave(target, input);
        editor.saved(input, saved.revision);
        cache(saved);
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
        if (current.value === input && current.busy !== "send") {
          editor.edit({ ...input, submissionId: undefined }, write);
          return true;
        }
      }
      // A failed revision stays available when the user returns to the project.
      useAppStore.getState().showToast(errorMessage(error, t), "error");
      return false;
    }
  };

  function loadInitialDraft() {
    if (!isDraft) return;
    const queryKey = queryKeys.draft(target);
    const initial = queryClient.getQueryState<Draft | null>(queryKey);
    const loaded = draft ?? (initial ? initial.data : null);
    editor.load(loaded, () => queryClient.fetchQuery({
      queryKey,
      staleTime: 0,
      queryFn: () => ipc.draftsGet(target),
    }), write);
  }

  function edit(change: Partial<Input> | ((input: Input) => Partial<Input>)) {
    loadInitialDraft();
    const previous = editor.snapshot().value ?? value;
    const patch = typeof change === "function" ? change(previous) : change;
    editor.edit({ ...previous, ...patch }, isDraft ? write : undefined);
  }

  function attach(files: Promise<Attachment | null>[]) {
    loadInitialDraft();
    editor.attach(value, files, isDraft ? write : undefined);
  }

  async function startThread(payload: Input, start: (input: Input) => Promise<unknown>) {
    loadInitialDraft();
    const independent = target.kind === "newIndependent";
    const cleared = await editor.submit(
      value, (input) => start(independent ? input : payload), write, independent ? payload : undefined,
      async (submitted) => {
        const revision = queryClient.getQueryData<Draft>(queryKeys.draft(target))?.revision;
        const saved = await ipc.draftsGet(target);
        if (!saved || saved.revision !== revision || saved.input.submissionId !== submitted.submissionId
          || editor.snapshot().value !== submitted) return;
        cache(saved);
        return saved.input;
      },
    );
    if (independent) {
      void queryClient.invalidateQueries({ queryKey: queryKeys.location(target) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.codexDefaults });
      if (!cleared) void queryClient.invalidateQueries({ queryKey: queryKeys.draft(target) });
    }
    if (cleared) cache(null);
    return cleared;
  }

  return {
    value,
    edit,
    busy: state.busy,
    attach,
    inputError: state.inputError ? errorMessage(state.inputError, t) : null,
    dismissInputError: editor.dismissInputError,
    clearIfCurrent: () => editor.clearIfCurrent(value),
    startThread,
  };
}
