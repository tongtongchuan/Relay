import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery } from "@tanstack/react-query";
import { Image as ImageIcon, ImageOff, ZoomIn } from "lucide-react";

import { useI18n } from "../i18n";
import { cn } from "../lib/cn";
import { basename } from "../lib/format";
import type { ConversationTarget } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { isLocalPath } from "../lib/localFiles";
import { Button } from "./ui/Button";
import { ConfirmModal } from "./ui/Dialogs";
import { Modal } from "./ui/Modal";

interface ImageProps {
  target: ConversationTarget;
  path: string;
  label?: string;
  thumbnail?: boolean;
}

export function LocalImage(props: ImageProps) {
  if (!isLocalPath(props.path)) return <span>{props.label}</span>;
  return <Preview key={JSON.stringify([props.target, props.path])} {...props} />;
}

function Preview({ target, path, label, thumbnail }: ImageProps) {
  const { t } = useI18n();
  const ipc = useIpc();
  const container = useRef<HTMLSpanElement>(null);
  const [visible, setVisible] = useState(typeof IntersectionObserver === "undefined");
  const [expanded, setExpanded] = useState(false);
  const [actualSize, setActualSize] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [confirmedPath, setConfirmedPath] = useState<string | null>(null);
  const [broken, setBroken] = useState(false);
  const name = label || basename(path) || t("timeline.image");
  const size = thumbnail ? "size-10 shrink-0" : "max-h-72 max-w-full";

  // Native reads are not deferred by loading="lazy" on a data URL.
  useEffect(() => {
    if (!container.current || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting), { rootMargin: "400px" });
    observer.observe(container.current);
    return () => observer.disconnect();
  }, []);

  const preview = useQuery({
    queryKey: ["image", target, path, confirmedPath],
    queryFn: () => ipc.imagePreview(target, path, confirmedPath),
    enabled: visible || expanded,
    retry: false, gcTime: 0, staleTime: Infinity,
  });
  const result = preview.data;
  const src = result?.kind === "ready" && /^data:image\/(png|jpeg|gif|webp|bmp);base64,/.test(result.src)
    ? result.src : null;
  const unavailable = preview.isError || (result?.kind === "ready" && (!src || broken));

  return <span ref={container} className={cn("inline-flex max-w-full items-center align-middle", thumbnail && size)}>
    {unavailable ? (
      <span className="inline-flex items-center gap-1 text-xs text-muted" title={t("file.failed") + " · " + path}>
        <ImageOff className="size-4" aria-label={t("file.failed")} />{!thumbnail && name}
      </span>
    ) : src ? (
      <button type="button" className="max-w-full cursor-zoom-in overflow-hidden rounded-lg"
        aria-label={t("file.zoom") + " · " + name} title={path} onClick={() => setExpanded(true)}>
        <img alt={name} src={src} className={cn(size, thumbnail ? "object-cover" : "object-contain")}
          onError={() => setBroken(true)} />
      </button>
    ) : result?.kind === "outside" ? (
      <button type="button" className="inline-flex items-center gap-1 text-xs text-accent-ink" title={result.path}
        aria-label={t("common.open") + " · " + name} onClick={() => setConfirm(true)}>
        <ZoomIn aria-hidden className="size-4" />{!thumbnail && name}
      </button>
    ) : <ImageIcon className="size-4 text-muted" aria-label={name} />}
    {result?.kind === "outside" && confirm && createPortal(
      <ConfirmModal open title={t("timeline.image")} body={t("file.outside")}
        confirmLabel={t("common.open")} cancelLabel={t("common.cancel")}
        onCancel={() => setConfirm(false)} onConfirm={() => setConfirmedPath(result.path)}>
        <p className="mt-3 break-all font-mono text-xs whitespace-pre-wrap">{result.path}</p>
      </ConfirmModal>, document.body)}
    {expanded && src && createPortal(
      <Modal open size="xl" title={<span className="break-all">{name}</span>}
        closeLabel={t("common.close")} onClose={() => { setExpanded(false); setActualSize(false); }}
        footer={<Button size="sm" onClick={() => setActualSize(!actualSize)}>
          {t(actualSize ? "file.fit" : "file.actualSize")}
        </Button>}>
        <img src={src} alt={name} className={actualSize ? "max-w-none" : "mx-auto h-[62vh] w-full object-contain"} />
      </Modal>, document.body)}
  </span>;
}
