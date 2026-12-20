import { useRef, useState } from "react";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import { basename } from "../lib/format";
import type { Attachment, Draft, ThreadOptions, ThreadSnapshot } from "../lib/ipc";
import { isActiveTurnStatus } from "../stores/threadStore";
import { useComposerInput } from "./useComposerInput";
import { useThreadActions } from "./useThreadActions";

type Delivery = "send" | "queue" | "steer";
type Action = Delivery | "compact" | "stop" | "goal" | "options" | "attach";

function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  const chunk = 0x8000;
  let binary = "";
  for (let offset = 0; offset < bytes.length; offset += chunk) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunk));
  }
  return btoa(binary);
}

async function fileToBase64(file: File): Promise<string> {
  if (typeof file.arrayBuffer === "function") {
    return arrayBufferToBase64(await file.arrayBuffer());
  }
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error ?? new Error("Could not read image"));
    reader.onload = () => {
      const result = String(reader.result ?? "");
      resolve(result.includes(",") ? result.slice(result.indexOf(",") + 1) : result);
    };
    reader.readAsDataURL(file);
  });
}

export function useComposerInteraction(
  projectId: number,
  snapshot: ThreadSnapshot | null,
  draft: Draft | null,
  archived: boolean,
) {
  const { t } = useI18n();
  const actions = useThreadActions();
  const { ipc } = actions;
  const input = useComposerInput(ipc, projectId, !snapshot, draft);
  const running = snapshot ? isActiveTurnStatus(snapshot.status) : false;
  const [inlineError, setInlineError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Action | null>(null);
  const [removingQueueId, setRemovingQueueId] = useState<number | null>(null);
  const [attaching, setAttaching] = useState(false);
  const pastes = useRef<Promise<void> | null>(null);
  const busyAction = busy ?? (attaching ? "attach" : null);

  async function run(action: Action, work: () => Promise<unknown>) {
    if (archived || busyAction || pastes.current) return false;
    setBusy(action);
    setInlineError(null);
    try {
      await work();
      return true;
    } catch (error) {
      setInlineError(errorMessage(error, t));
      return false;
    } finally {
      setBusy(null);
    }
  }

  async function submit(intent: Delivery = "send") {
    const { text, attachments } = input.value;
    const trimmed = text.trim();
    if (archived || busyAction || (!trimmed && !attachments.length)) return false;

    let sent: boolean;
    if (trimmed === "/compact" && !attachments.length) {
      if (!snapshot || running) {
        setInlineError(t(snapshot ? "composer.compactRunningError" : "composer.compactDraftError"));
        return false;
      }
      sent = await run("compact", () => ipc.threadCompact(snapshot.threadId));
    } else if (!snapshot) {
      sent = await run("send", () => input.startThread(
        () => actions.startThread(projectId, trimmed, attachments),
      ));
    } else if (intent === "send") {
      // The runtime decides whether to queue under the same lock as completion.
      sent = await run("send", () => ipc.threadSend(snapshot.threadId, trimmed, attachments));
    } else {
      const { threadId, activeTurnId } = snapshot;
      if (!running || !activeTurnId) {
        setInlineError(t("composer.deliveryUnavailable"));
        return false;
      }
      sent = await run(intent, () => intent === "queue"
        ? ipc.threadQueueAdd(threadId, trimmed, attachments, activeTurnId)
        : ipc.threadSteer(threadId, trimmed, attachments, activeTurnId));
    }
    return sent && input.clearIfCurrent();
  }

  function append(images: Attachment[]) {
    input.edit(({ attachments }) => ({ attachments: [...attachments, ...images] }));
  }

  function pasteImages(files: File[]) {
    if (archived || !files.length) return;
    setAttaching(true);
    setInlineError(null);
    // Save concurrently, but publish complete batches in clipboard order.
    // An early failure must not unlock delivery while other files are saving.
    const saves = Promise.allSettled(files.map(async (file) =>
      ipc.attachmentSave(file.name || "pasted-image.png", await fileToBase64(file)),
    ));
    const batch = Promise.all([pastes.current, saves]).then(([, results]) => {
      const images = results.flatMap((result) => result.status === "fulfilled" ? [result.value] : []);
      if (images.length) append(images);
      const failure = results.find((result) => result.status === "rejected");
      if (failure) setInlineError(errorMessage(failure.reason, t));
    }).finally(() => {
      if (pastes.current === batch) {
        pastes.current = null;
        setAttaching(false);
      }
    });
    pastes.current = batch;
  }

  function pickImage() {
    return run("attach", async () => {
      const path = await ipc.dialogPickImage();
      if (!path) return;
      append([{
        id: `picked-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        path,
        name: basename(path),
        mimeType: null,
      }]);
    });
  }

  async function removeQueueItem(itemId: number) {
    if (!snapshot || archived || removingQueueId != null) return;
    setRemovingQueueId(itemId);
    setInlineError(null);
    try {
      await ipc.threadQueueRemove(snapshot.threadId, itemId);
    } catch (error) {
      setInlineError(errorMessage(error, t));
    } finally {
      setRemovingQueueId(null);
    }
  }

  return {
    value: input.value,
    edit: input.edit,
    running,
    busyAction,
    inlineError,
    dismissError: () => setInlineError(null),
    submit,
    pickImage,
    pasteImages,
    removingQueueId,
    removeQueueItem,
    stopTurn: () => snapshot && running && run("stop", () => actions.interrupt(snapshot.threadId)),
    changeOptions: (patch: Partial<ThreadOptions>) =>
      snapshot && run("options", () => actions.setOptions(snapshot, patch)),
    changeGoal: (objective: string) => snapshot && run("goal", () => objective
      ? actions.setGoal(snapshot.threadId, objective)
      : actions.clearGoal(snapshot.threadId)),
  };
}
