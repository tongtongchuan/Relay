import { useEffect, useMemo, useSyncExternalStore } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { Draft, RelayIpc } from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";

type Input = Pick<Draft, "text" | "attachments">;
type Write = (input: Input) => Promise<boolean>;
const empty: Input = { text: "", attachments: [] };

// A project can have successive editors while a save or first turn is in flight.
// The input object identifies a revision, including an explicit empty edit.
class ComposerInput {
  private current: Input | null = null;
  private dirty = false;
  private submitting: Input | null = null;
  private listeners = new Set<() => void>();
  private writes = Promise.resolve();
  private pending?: () => void;
  private timer?: ReturnType<typeof setTimeout>;

  snapshot = () => this.current;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
      if (!this.listeners.size && !this.dirty) this.current = null;
    };
  };

  private publish(input: Input, dirty: boolean) {
    this.dirty = dirty;
    this.current = dirty || this.listeners.size ? input : null;
    for (const listener of this.listeners) listener();
  }

  edit(input: Input, write?: Write) {
    this.publish(input, true);
    if (!write) return;
    clearTimeout(this.timer);
    this.pending = () => {
      this.writes = this.writes.then(async () => {
        const saved = await write(input);
        if (saved && input === this.current && input !== this.submitting) this.publish(input, false);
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
    if (this.current !== input) return false;
    this.publish(empty, false);
    return true;
  }

  async submit(input: Input, start: () => Promise<unknown>, write: Write) {
    clearTimeout(this.timer);
    this.pending = undefined;
    this.submitting = input;
    this.publish(input, true);
    await this.writes;
    try {
      await start();
    } catch (error) {
      if (this.current === input) {
        this.edit(input, write);
        this.flush();
      }
      throw error;
    } finally {
      if (this.submitting === input) this.submitting = null;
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
  const local = useSyncExternalStore(editor.subscribe, editor.snapshot);
  const value = local ?? (isDraft ? draft : null) ?? empty;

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
    const previous = editor.snapshot() ?? value;
    const patch = typeof change === "function" ? change(previous) : change;
    editor.edit({ ...previous, ...patch }, isDraft ? write : undefined);
  }

  function clearIfCurrent() {
    if (!editor.clearIfCurrent(value)) return false;
    if (isDraft) cache(null);
    return true;
  }

  return {
    value,
    edit,
    clearIfCurrent,
    startThread: (start: () => Promise<unknown>) => editor.submit(value, start, write),
  };
}
