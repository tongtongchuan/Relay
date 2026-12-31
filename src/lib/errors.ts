import type { CoreError } from "./ipc";

export interface NormalizedError {
  code: string;
  message: string;
  detail: string | null;
  raw: unknown;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

export function normalizeError(error: unknown): NormalizedError {
  if (isRecord(error)) {
    const candidate = error as Partial<CoreError> & { error?: unknown };
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return {
        code: candidate.code,
        message: candidate.message,
        detail: typeof candidate.detail === "string" ? candidate.detail : null,
        raw: error,
      };
    }
    if (candidate.error) return normalizeError(candidate.error);
  }
  if (error instanceof Error) {
    return { code: "error", message: error.message, detail: null, raw: error };
  }
  if (typeof error === "string") {
    return { code: "error", message: error, detail: null, raw: error };
  }
  return {
    code: "error",
    message: "Something went wrong.",
    detail: null,
    raw: error,
  };
}

const CODE_TO_KEY: Record<string, string> = {
  "codex.home_changed": "error.codexHomeChanged",
  "codex.home_invalid": "error.codexHome",
  "codex.missing": "error.codexMissing",
  "codex.version_too_old": "error.codexVersionTooOld",
  "codex.not_logged_in": "error.codexNotLoggedIn",
  "codex.unavailable": "error.codexUnavailable",
  "codex.protocol_error": "error.codexProtocol",
  "codex.process_exited": "error.codexProcessExited",
  "project.busy": "sidebar.projectBusy",
  "thread.options_busy": "composer.optionsLocked",
  "project.not_found": "error.projectNotFound",
  "project.path_invalid": "error.projectPathInvalid",
  "project.already_exists": "error.projectAlreadyExists",
  "project.conflict": "error.projectConflict",
  "project.reopen_required": "error.projectReopenRequired",
  "project.multi_root_unsupported": "error.projectMultiRootUnsupported",
  "directory.overlap": "directory.overlap",
  "directory.invalid": "directory.invalid",
  "archive.starting": "sidebar.archiveStarting",
  "archive.running": "sidebar.archiveRunning",
  "archive.waiting": "sidebar.archiveWaiting",
  "thread.busy": "directory.busy",
  "thread.input_too_large": "error.inputTooLarge",
  "thread.permissions_reset": "error.permissionsReset",
  "thread.options_invalid": "error.invalidOptions",
  "reading.unsaved": "timeline.saveError",
  "draft.unsaved": "error.saveDraft",
  "thread.already_sent": "error.alreadySent",
  "thread.start_uncertain": "error.startUncertain",
  "thread.not_found": "error.threadNotFound",
  "thread.missing": "error.threadNotFound",
  "thread.history_incomplete": "error.historyIncomplete",
  "fork.busy": "fork.busy",
  "fork.position": "fork.position",
  "fork.unsupported": "fork.unsupported",
  "fork.unverified": "fork.unverified",
  "fork.uncertain": "fork.uncertain",
  "fork.created": "fork.created",
  "thread.not_ready": "error.threadNotReady",
  "thread.not_active": "error.threadNotActive",
  "thread.delivery_uncertain": "error.deliveryUncertain",
  "thread.read_only": "error.threadReadOnly",
  "approval.not_pending": "error.approvalNotPending",
  "question.invalid_response": "error.invalidResponse",
  "attachment.too_large": "error.attachmentTooLarge",
  "attachment.invalid": "error.attachmentInvalid",
  "file.unavailable": "file.unavailable",
  "file.unsafe": "file.unsafe",
  "attachment.images_unsupported": "composer.noImages",
  "attachment.images_unsupported_by_turn": "error.turnImagesUnsupported",
  "updater.unavailable": "error.updaterUnavailable",
  "updater.confirmation_required": "error.updaterConfirmationRequired",
};

export function errorMessage(
  error: unknown,
  t: (key: string, vars?: Record<string, string | number>) => string,
): string {
  const normalized = normalizeError(error);
  const key = CODE_TO_KEY[normalized.code];
  if ((normalized.code === "fork.created" || normalized.code === "fork.unverified") && normalized.detail) {
    return t(key) + " " + normalized.detail;
  }
  if (normalized.code === "project.path_invalid" && normalized.detail) {
    return t("error.projectPathInvalidDetail", { path: normalized.detail });
  }
  if (normalized.code === "project.already_exists" && normalized.detail) {
    return t("error.projectFolderDuplicate", { path: normalized.detail });
  }
  if (normalized.code === "directory.invalid" && normalized.detail) return t(key) + " " + normalized.detail;
  if (key) return t(key);
  if (normalized.message) return normalized.message;
  return t("error.generic");
}
