import { useState } from "react";

import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import type { AttachmentSource, ConversationTarget, Draft, DraftOptions, ThreadOptions, ThreadSnapshot } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { isActiveTurnStatus } from "../stores/threadStore";
import { useComposerInput } from "./useComposerInput";
import { useOptionsPending, useThreadActions } from "./useThreadActions";

type Delivery = "send" | "queue" | "steer";
type Action = Delivery | "command" | "compact" | "stop" | "goal" | "options" | "restore";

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

  async function submit(intent: Delivery = "send", options?: DraftOptions, command?: { text: string; goal?: boolean }) {
    const { attachments } = input.value;
    const text = command?.text ?? input.value.text;
    const trimmed = text.trim();
    if (archived || (!trimmed && !attachments.length && !input.value.references?.length)) return false;

    const compact = trimmed === "/compact" && !attachments.length && !input.value.references?.length;
    if (compact) {
      if (!snapshot || running) {
        setInlineError(t(snapshot ? "composer.compactRunningError" : "composer.compactDraftError"));
        return false;
      }
      if (deliveryBusy) {
        setInlineError(t("composer.compactBusyError"));
        return false;
      }
    }
    if (busyAction) return false;
    setInlineError(null);
    if (!snapshot) {
      const { navigationRevision } = useAppStore.getState();
      return input.submit({ ...input.value, text: target.kind === "newIndependent" ? text : trimmed, options, ...(command?.goal && { startGoal: true }) },
        async (message, revision) => {
          const started = await actions.startThread(target, message, revision, navigationRevision);
          if (message.startGoal) {
            // The objective has already been delivered. Never retry the first turn
            // just because setting persistent Goal failed.
            try { await actions.setGoal(started.threadId, text); }
            catch (error) { useAppStore.getState().showToast(t("command.goalFailed") + " " + errorMessage(error, t), "error"); }
          }
        }, !!command,
      );
    }
    if (optionsPending) {
      setInlineError(t("composer.optionsPending"));
      return false;
    }
    const { threadId, activeTurnId } = snapshot;
    if (intent !== "send" && (!running || !activeTurnId)) {
      setInlineError(t("composer.deliveryUnavailable"));
      return false;
    }
    return input.submit(command ? { ...input.value, text } : input.value, (_, revision) => ipc.threadSubmitDraft(threadId, revision,
      intent === "send" ? { type: "send" } : { type: intent, expectedTurnId: activeTurnId! },
    ), !!command);
  }

  function dismissError() {
    setInlineError(null);
    input.dismissInputError();
  }

  function pasteImages(files: File[]) {
    if (archived || !files.length) return;
    setInlineError(null);
    input.attach(Promise.allSettled(files.map(async (file) =>
      ipc.attachmentSave(file.name || "pasted-image.png", await fileToBase64(file)),
    )).then((results) => ({
      attachments: results.flatMap((result) => result.status === "fulfilled" ? [result.value] : []),
      error: results.find((result) => result.status === "rejected")?.reason,
    })));
  }

  function addFiles(source: AttachmentSource, allowImages: boolean) {
    if (archived || (busyAction && busyAction !== "attach" && busyAction !== "load")) return;
    setInlineError(null);
    input.attach(ipc.attachmentAdd(source, allowImages));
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
    held: input.held,
    settleReceipt: input.settleReceipt,
    restoreHeld: (row: Draft) => run("restore", () => input.restoreHeld(row)),
    discardHeld: (revision: number) => run("restore", () => input.discardHeld(revision)),
    value: input.value,
    edit: input.edit,
    replaceCommand: input.replaceCommand,
    fork: () => snapshot && run("command", () => actions.forkThread(snapshot.threadId)),
    newThread: () => actions.newThread(snapshot?.projectId ?? (target.kind === "newProject" ? target.projectId : null)),
    pauseGoal: (paused: boolean) => snapshot && run("goal", () => ipc.threadSetGoalPaused(snapshot.threadId, paused)),
    flush: input.flush,
    running,
    busyAction,
    deliveryBusy,
    inlineError: inlineError ?? input.inputError,
    showError: setInlineError,
    dismissError,
    submit,
    addFiles,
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
      input.edit({ options: patch });
    },
    changeGoal: (objective: string) => snapshot && run("goal", () => objective
      ? actions.setGoal(snapshot.threadId, objective)
      : actions.clearGoal(snapshot.threadId)),
  };
}
