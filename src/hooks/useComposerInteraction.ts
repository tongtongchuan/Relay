import { useState } from "react";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import { basename } from "../lib/format";
import type { Attachment, ConversationTarget, Draft, DraftOptions, ThreadOptions, ThreadSnapshot } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus } from "../stores/threadStore";
import { useComposerInput } from "./useComposerInput";
import { useOptionsPending, useThreadActions } from "./useThreadActions";

type Delivery = "send" | "queue" | "steer";
type Action = Delivery | "compact" | "stop" | "goal" | "options";

const draftDefaults: DraftOptions = {
  model: null,
  thinking: null,
  approvalPreset: null,
  planMode: false,
};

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
  target: ConversationTarget,
  snapshot: ThreadSnapshot | null,
  draft: Draft | null,
  archived: boolean,
) {
  const { t } = useI18n();
  const actions = useThreadActions();
  const { ipc } = actions;
  const input = useComposerInput(ipc, target, draft);
  const running = snapshot ? isActiveTurnStatus(snapshot.status) : false;
  const [inlineError, setInlineError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Action | null>(null);
  const [removingQueueId, setRemovingQueueId] = useState<number | null>(null);
  const busyAction = busy ?? input.busy;
  const optionsPending = useOptionsPending(ipc, snapshot?.threadId);
  const deliveryBusy = busyAction !== null || optionsPending;

  async function run(action: Action, work: () => Promise<unknown>) {
    if (archived || busyAction) return false;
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

  async function submit(intent: Delivery = "send", options?: DraftOptions) {
    const { text, attachments } = input.value;
    const trimmed = text.trim();
    if (archived || (!trimmed && !attachments.length)) return false;

    let sent: boolean;
    if (trimmed === "/compact" && !attachments.length) {
      if (!snapshot || running) {
        setInlineError(t(snapshot ? "composer.compactRunningError" : "composer.compactDraftError"));
        return false;
      }
      if (deliveryBusy) {
        setInlineError(t("composer.compactBusyError"));
        return false;
      }
      sent = await run("compact", () => ipc.threadCompact(snapshot.threadId));
    } else if (!snapshot) {
      if (busyAction) return false;
      setInlineError(null);
      // A queued draft write can outlive this editor before IPC even starts.
      const { navigationRevision } = useAppStore.getState();
      return input.startThread({ ...input.value, text: trimmed, options },
        (message) => actions.startThread(target, message, navigationRevision),
      );
    } else if (optionsPending) {
      setInlineError(t("composer.optionsPending"));
      return false;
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

  function dismissError() {
    setInlineError(null);
    input.dismissInputError();
  }

  function attach(files: Promise<Attachment | null>[]) {
    setInlineError(null);
    input.attach(files);
  }

  function pasteImages(files: File[]) {
    if (archived || !files.length) return;
    attach(files.map(async (file) =>
      ipc.attachmentSave(file.name || "pasted-image.png", await fileToBase64(file)),
    ));
  }

  function pickImage() {
    if (archived || busyAction) return;
    return attach([ipc.dialogPickImage().then((path) => path ? {
      id: `picked-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
      path,
      name: basename(path),
      mimeType: null,
    } : null)]);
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
    deliveryBusy,
    inlineError: inlineError ?? input.inputError,
    showError: setInlineError,
    dismissError,
    submit,
    pickImage,
    pasteImages,
    removeAttachment: (id: string) => {
      dismissError();
      input.edit(({ attachments }) => ({ attachments: attachments.filter((item) => item.id !== id) }));
    },
    removingQueueId,
    removeQueueItem,
    stopTurn: () => snapshot && running && run("stop", () => actions.interrupt(snapshot.threadId)),
    changeOptions: (patch: Partial<ThreadOptions> | { approvalPreset: null }) => {
      if (snapshot) {
        if (patch.approvalPreset === null) return;
        return run("options", () => actions.setOptions(snapshot, patch));
      }
      if (archived || busyAction) return;
      dismissError();
      input.edit(({ options, submissionId }) => {
        const next: DraftOptions = { ...draftDefaults, ...options, ...patch };
        if (target.kind === "newIndependent" && submissionId && patch.approvalPreset === null) {
          next.approvalPreset = "appDefault";
        }
        return { options: next };
      });
    },
    changeGoal: (objective: string) => snapshot && run("goal", () => objective
      ? actions.setGoal(snapshot.threadId, objective)
      : actions.clearGoal(snapshot.threadId)),
  };
}
