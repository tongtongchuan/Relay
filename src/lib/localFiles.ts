import { createContext } from "react";
import type { Attachment, ConversationTarget } from "./ipc";

// Only messages with an identified working directory can resolve local URLs.
export const FileTarget = createContext<ConversationTarget | null>(null);

export function isImageAttachment(attachment: Attachment) {
  return attachment.mimeType?.startsWith("image/") ?? /\.(png|jpe?g|gif|webp|bmp)$/i.test(attachment.path);
}

// Files on Windows may have drive letters, but no URL or UNC authority is
// ever a local path. In particular do not fetch network shares for previews.
export function isLocalPath(path: string) {
  return !!path && !/^[\\/]{2}/.test(path) &&
    (!/^[a-z][a-z0-9+.-]*:/i.test(path) || /^[a-z]:[\\/]/i.test(path)) &&
    !/[\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(path);
}

export function localLink(href: string) {
  if (href.startsWith("#") || href.startsWith("?")) return;
  const [location, fragment] = href.split("#");
  let raw = location.split("?")[0];
  if (/^file:/i.test(raw)) {
    if (!/^file:\/\/(?:localhost)?\//i.test(raw)) return;
    raw = raw.replace(/^file:\/\/(?:localhost)?/i, "").replace(/^\/([a-z]:\/)/i, "$1");
  }
  let path: string;
  try {
    path = decodeURIComponent(raw);
  } catch {
    return;
  }
  if (/^(?:javascript|vbscript|data|blob|mailto|https?|ftp|file):/i.test(path)) return;
  const suffix = /:(\d+)(?::\d+)?$/.exec(path);
  if (suffix) path = path.slice(0, suffix.index);
  if (!isLocalPath(path)) return;
  const line = Number(/^L?(\d+)(?:C\d+)?(?:-L?\d+(?:C\d+)?)?$/i.exec(fragment ?? "")?.[1] ?? suffix?.[1]);
  return { path, line: line > 0 && line <= 0xffffffff ? line : null };
}
