import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { Attachment, Draft, RelayIpc } from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";

type Input = Pick<Draft, "text" | "attachments">;
type Write = (input: Input) => Promise<boolean>;
const empty: Input = { text: "", attachments: [] };

// A project can have successive editors while a save or first turn is in flight.
// The input object identifies a revision, including an explicit empty edit.
class ComposerInput {
  private state: { value: Input | null; busy: "attach" | "send" | null } = {
    value: null, busy: null,
  };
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

  private publish(input: Input | null, dirty: boolean) {
    this.dirty = dirty;
    const busy = this.submitting ? "send" : this.attaching ? "attach" : null;
    // A pending attachment still needs the latest text, even if its save
    // finished after the last editor unmounted.
    const value = dirty || busy || this.listeners.size ? input : null;
    this.state = { value, busy };
    for (const listener of this.listeners) listener();
  }

  attach(input: Input, files: Promise<Attachment | null>[], write?: Write) {
    // Start all saves immediately. Apply batches in paste order to the current
    // revision, and keep the delivery guard until every file has settled.
    const saves = Promise.allSettled(files);
    const batch = Promise.all([this.attaching, saves]).then(([, results]) => {
      const images = results.flatMap((result) =>
        result.status === "fulfilled" && result.value ? [result.value] : [],
      );
      if (images.length) {
        const latest = this.state.value ?? input;
        this.edit({ ...latest, attachments: [...latest.attachments, ...images] }, write);
        if (!this.listeners.size) this.flush();
      }
    }).finally(() => {
      if (this.attaching === batch) {
        this.attaching = null;
        this.publish(this.state.value, this.dirty);
      }
    });
    this.attaching = batch;
    this.publish(this.state.value ?? input, this.dirty);
    return saves;
  }

  edit(input: Input, write?: Write) {
    this.publish(input, true);
    if (!write) return;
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
    this.publish(input, true);
    await this.writes;
    try {
      await start();
      return this.clearIfCurrent(input);
    } catch (error) {
      if (this.state.value === input) {
        this.edit(input, write);
        this.flush();
      }
      throw error;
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

  const write: Write = async ({ text, attachments }) => {
    try {
      let saved = null;
      if (text.trim() || attachments.length) saved = await ipc.draftsSave(projectId, text, attachments);
      else await ipc.draftsClear(projectId);
      cache(saved);
      return true;
    } catch (error) {
      // A failed revision stays available when the user returns to the project.
      useAppStore.getState().showToast(errorMessage(error, t), "error");
      return false;
    }
  };

  function edit(change: Partial<Input> | ((input: Input) => Partial<Input>)) {
    const previous = editor.snapshot().value ?? value;
    const patch = typeof change === "function" ? change(previous) : change;
    editor.edit({ ...previous, ...patch }, isDraft ? write : undefined);
  }

  async function startThread(start: () => Promise<unknown>) {
    const cleared = await editor.submit(value, start, write);
    if (cleared) cache(null);
    return cleared;
  }

  return {
    value,
    edit,
    busy: state.busy,
    attach: (files: Promise<Attachment | null>[]) => editor.attach(value, files, isDraft ? write : undefined),
    clearIfCurrent: () => editor.clearIfCurrent(value),
    startThread,
  };
}
