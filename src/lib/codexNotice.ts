type Translate = (key: string, vars?: Record<string, string | number>) => string;

/** Codex reports trouble with the connection in English only. Other messages stay as they are. */
export function codexNotice(message: string, t: Translate, willRetry = false): string {
  if (message.startsWith("project.reopen_required:")) return t("error.projectReopenRequired");
  const retry = /^Reconnecting\.\.\. (.+)$/.exec(message)?.[1];
  if (retry === "waiting for network") return t("thread.waitingForNetwork");
  if (retry) return t("thread.reconnecting", { attempt: retry });
  const reason = /^stream disconnected before completion: (.+)$/s.exec(message)?.[1];
  const text = reason ? t("thread.disconnected", { reason }) : message;
  return willRetry ? t("thread.retrying", { message: text }) : text;
}
