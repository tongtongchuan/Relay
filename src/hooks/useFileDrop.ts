import { useEffect, useEffectEvent, useState, type RefObject } from "react";
import type { DragDropEvent } from "@tauri-apps/api/webview";

import { useIpc } from "../lib/ipc/context";

export function useFileDrop(ref: RefObject<HTMLElement | null>, enabled: boolean, onDrop: (paths: string[]) => void) {
  const ipc = useIpc();
  const [over, setOver] = useState(false);

  const handle = useEffectEvent((event: DragDropEvent) => {
    const box = ref.current;
    if (!box || !enabled || event.type === "leave" || document.querySelector('[aria-modal="true"]')) {
      setOver(false);
      return;
    }
    // Tauri emits physical webview coordinates. DOM hit-testing uses CSS pixels.
    const { x, y } = event.position;
    const bounds = box.getBoundingClientRect();
    const scale = window.devicePixelRatio || 1;
    const inside = x / scale >= bounds.left && x / scale < bounds.right &&
      y / scale >= bounds.top && y / scale < bounds.bottom;
    setOver(inside && event.type !== "drop");
    if (inside && event.type === "drop" && event.paths.length) onDrop(event.paths);
  });

  useEffect(() => {
    let active = true;
    const subscription = ipc.subscribeFileDrop((event) => { if (active) handle(event); })
      .catch((error) => { console.warn("Could not subscribe to file drops", error); });
    return () => {
      active = false;
      void subscription.then((stop) => stop?.());
    };
  }, [ipc]);

  return enabled && over;
}
