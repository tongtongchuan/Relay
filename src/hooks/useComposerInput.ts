import { useCallback, useEffect, useRef, useState } from "react";

import type { Attachment, Draft, RelayIpc } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";

type Input = Pick<Draft, "text" | "attachments">;
type DraftAction = (text: string, attachments: Attachment[]) => Promise<unknown>;

interface DraftActions {
  onSaveDraft?: DraftAction;
  onClearDraft?: () => Promise<unknown>;
  onStartThread?: DraftAction;
}

// An editor can unmount and be replaced while its writes or first turn are pending.
// Share ordering across editors, without retaining the draft contents after a write.
class ProjectDraft {
  private writes = Promise.resolve();
  private revision = 0;

  edit() {
    return ++this.revision;
  }

  save(revision: number, write: () => Promise<unknown>) {
    if (revision !== this.revision) return;
    this.writes = this.writes.then(async () => { await write(); }).catch(() => undefined);
  }

  async submit(start: () => Promise<unknown>, restore: () => Promise<unknown>) {
    const revision = this.edit();
    await this.writes;
    try {
      await start();
    } catch (error) {
      // A different editor may already have saved or cleared a newer revision.
      this.save(revision, restore);
      throw error;
    }
  }
}

const projects = new WeakMap<RelayIpc, Map<number, ProjectDraft>>();

function projectDraft(ipc: RelayIpc, projectId: number) {
  let drafts = projects.get(ipc);
  if (!drafts) {
    drafts = new Map();
    projects.set(ipc, drafts);
  }
  let draft = drafts.get(projectId);
  if (!draft) {
    draft = new ProjectDraft();
    drafts.set(projectId, draft);
  }
  return draft;
}

export function useComposerInput(
  projectId: number,
  isDraft: boolean,
  draft: Draft | null,
  actions: DraftActions,
) {
  const ipc = useIpc();
  const [value, setValue] = useState<Input>({ text: "", attachments: [] });
  const current = useRef(value);
  const initialized = useRef(false);
  const pending = useRef<number | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const callbacks = useRef(actions);
  useEffect(() => { callbacks.current = actions; });

  useEffect(() => {
    if (!isDraft || !draft || initialized.current) return;
    initialized.current = true;
    current.current = { text: draft.text, attachments: draft.attachments };
    setValue(current.current);
  }, [draft, isDraft]);

  const persist = useCallback(({ text, attachments }: Input) => {
    const { onSaveDraft, onClearDraft } = callbacks.current;
    if (text.trim() || attachments.length) {
      return onSaveDraft ? onSaveDraft(text, attachments) : ipc.draftsSave(projectId, text, attachments);
    }
    return onClearDraft ? onClearDraft() : ipc.draftsClear(projectId);
  }, [ipc, projectId]);

  const flush = useCallback(() => {
    clearTimeout(timer.current);
    const revision = pending.current;
    if (revision === null) return;
    pending.current = null;
    const input = current.current;
    projectDraft(ipc, projectId).save(revision, () => persist(input));
  }, [ipc, persist, projectId]);

  useEffect(() => {
    if (!isDraft) return;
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
  }, [flush, isDraft]);

  function edit(change: Partial<Input> | ((input: Input) => Partial<Input>)) {
    initialized.current = true;
    const previous = current.current;
    current.current = { ...previous, ...(typeof change === "function" ? change(previous) : change) };
    setValue(current.current);
    if (isDraft) {
      pending.current = projectDraft(ipc, projectId).edit();
      clearTimeout(timer.current);
      timer.current = setTimeout(flush, 350);
    }
  }

  function startThread() {
    const submitted = current.current;
    const { onStartThread } = callbacks.current;
    const start = onStartThread ?? ((text, files) => ipc.threadStart(projectId, text, files));
    clearTimeout(timer.current);
    pending.current = null;
    return projectDraft(ipc, projectId).submit(
      () => start(submitted.text.trim(), submitted.attachments),
      () => persist(submitted),
    );
  }

  function clearIfCurrent(submitted: Input) {
    if (submitted !== current.current) return false;
    current.current = { text: "", attachments: [] };
    setValue(current.current);
    return true;
  }

  return { value, edit, startThread, clearIfCurrent };
}
