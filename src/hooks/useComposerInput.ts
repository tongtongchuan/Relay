import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { Attachment, Draft, RelayIpc } from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";

type Input = Pick<Draft, "text" | "attachments" | "options">;
type Write = (input: Input) => Promise<boolean>;
const empty: Input = { text: "", attachments: [] };

function hasContent(input: Input) {
  return input.text.trim().length > 0 || input.attachments.length > 0;
}

// A project can have successive editors while a save or first turn is in flight.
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
  private submitting: Input | null = null;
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

  load(loaded: boolean, read: () => Promise<Draft | null>, write: Write) {
    if (this.loading || (!this.readFailed && (loaded || this.state.value))) return;
    // Until the initial read finishes only text is editable. Hold writes
    // and image batches so that placeholder attachments never reach disk.
    this.loading = read().then((draft) => {
      this.readFailed = false;
      this.loading = null;
      const stored = draft ?? empty;
      if (this.dirty || this.pendingImages.length) {
        const text = this.state.value?.text ?? stored.text;
        const attachments = [...stored.attachments, ...this.pendingImages];
        this.pendingImages = [];
        this.edit({ text, attachments, options: stored.options }, write, stored);
        if (!this.listeners.size) this.flush();
      } else {
        this.publish(draft, false);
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

  edit(input: Input, write?: Write, previous = this.state.value) {
    if (write && !this.loading && !hasContent(input)) {
      // Before the first keystroke, choices belong only to this mounted editor.
      if (!previous || !hasContent(previous)) {
        this.publish(input, false);
        return;
      }
      // A pending paste may be replacing the last text or attachment.
      if (this.attaching) {
        this.publish(input, true);
        void this.attaching.then(() => {
          const latest = this.state.value;
          if (latest && !hasContent(latest)) this.edit(latest, write, previous);
          if (!this.listeners.size) this.flush();
        });
        return;
      }
      input = { ...input, options: undefined };
    }
    if (this.submitting && previous === this.submitting && input !== this.submitting) {
      // A new draft typed during submission must not inherit the old permissions.
      input = { ...input, options: undefined };
    }
    this.publish(input, true);
    if (!write || this.loading) return;
    clearTimeout(this.timer);
    this.pending = () => {
      this.writes = this.writes.then(async () => {
        const saved = await write(input);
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

  clearIfCurrent(input: Input) {
    if (this.state.value !== input) return false;
    this.publish(empty, false);
    return true;
  }

  async submit(input: Input, start: () => Promise<unknown>, write: Write) {
    if (this.state.busy || (this.state.value && input !== this.state.value)) return false;
    clearTimeout(this.timer);
    this.pending = undefined;
    this.submitting = input;
    this.publish(input, true, null);
    await this.writes;
    try {
      await start();
      return this.clearIfCurrent(input);
    } catch (error) {
      if (this.state.value === input) {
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

const projects = new WeakMap<RelayIpc, Map<number, ComposerInput>>();

function projectDraft(ipc: RelayIpc, projectId: number) {
  let drafts = projects.get(ipc);
  if (!drafts) {
    drafts = new Map();
    projects.set(ipc, drafts);
  }
  let draft = drafts.get(projectId);
  if (!draft) {
    draft = new ComposerInput();
    drafts.set(projectId, draft);
  }
  return draft;
}

export function useComposerInput(
  ipc: RelayIpc,
  projectId: number,
  isDraft: boolean,
  draft: Draft | null,
) {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const editor = useMemo(
    () => isDraft ? projectDraft(ipc, projectId) : new ComposerInput(),
    [ipc, isDraft, projectId],
  );
  const state = useSyncExternalStore(editor.subscribe, editor.snapshot);
  const value = state.value ?? (isDraft ? draft : null) ?? empty;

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
    const queryKey = queryKeys.draft(projectId);
    void queryClient.cancelQueries({ queryKey });
    queryClient.setQueryData(queryKey, saved);
  }

  const write: Write = async (input) => {
    try {
      if (hasContent(input)) {
        const { text, attachments, options } = input;
        cache(await ipc.draftsSave(projectId, text, attachments, options ?? null));
      } else {
        await ipc.draftsClear(projectId);
        cache(null);
      }
      return true;
    } catch (error) {
      // A failed revision stays available when the user returns to the project.
      useAppStore.getState().showToast(errorMessage(error, t), "error");
      return false;
    }
  };

  function loadInitialDraft() {
    if (!isDraft) return;
    const queryKey = queryKeys.draft(projectId);
    const initial = queryClient.getQueryState<Draft | null>(queryKey);
    const loaded = !!draft || !initial || initial.data === null;
    editor.load(loaded, () => queryClient.ensureQueryData({
      queryKey,
      queryFn: () => ipc.draftsGet(projectId),
    }), write);
  }

  function edit(change: Partial<Input> | ((input: Input) => Partial<Input>)) {
    loadInitialDraft();
    const previous = editor.snapshot().value ?? value;
    const patch = typeof change === "function" ? change(previous) : change;
    editor.edit({ ...previous, ...patch }, isDraft ? write : undefined, previous);
  }

  function attach(files: Promise<Attachment | null>[]) {
    loadInitialDraft();
    editor.attach(value, files, isDraft ? write : undefined);
  }

  async function startThread(start: () => Promise<unknown>) {
    loadInitialDraft();
    const cleared = await editor.submit(value, start, write);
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
