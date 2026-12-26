import { useEffect, useRef, useState } from "react";
import { GripVertical } from "lucide-react";
import { useI18n } from "../i18n";

const clampWidth = (width: number) => Math.max(232, Math.min(440, Math.round(width)));

export function SidebarResize({ width, commit }: { width: number; commit: (width: number) => void }) {
  const { t } = useI18n();
  const drag = useRef<{ id: number; offset: number } | null>(null);
  return (
    <div role="separator" aria-label={t("sidebar.resize")} aria-orientation="vertical"
      aria-valuemin={232} aria-valuemax={440} aria-valuenow={width} tabIndex={0}
      className="absolute inset-y-0 right-0 w-1.5 touch-none cursor-col-resize select-none hover:bg-accent/30 focus-visible:bg-accent"
      onKeyDown={(event) => {
        const next = { ArrowLeft: width - 12, ArrowRight: width + 12, Home: 232, End: 440 }[event.key];
        if (next === undefined || event.altKey || event.nativeEvent.isComposing) return;
        event.preventDefault();
        commit(clampWidth(next));
      }}
      onPointerDown={(event) => {
        if (event.button !== 0 || drag.current) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { id: event.pointerId, offset: event.clientX - width };
      }}
      onPointerMove={(event) => {
        if (event.pointerId !== drag.current?.id) return;
        event.currentTarget.parentElement!.style.width = clampWidth(event.clientX - drag.current.offset) + "px";
      }}
      onPointerUp={(event) => {
        if (event.pointerId !== drag.current?.id) return;
        commit(clampWidth(event.clientX - drag.current.offset));
        drag.current = null;
      }}
      onLostPointerCapture={(event) => {
        if (event.pointerId !== drag.current?.id) return;
        drag.current = null;
        event.currentTarget.parentElement!.style.width = width + "px";
      }} />
  );
}

interface Drag {
  pointerId: number;
  source: HTMLElement;
  marker?: HTMLElement;
  y: number;
  frame?: number;
  update?: () => void;
}

function clear(drag: Drag) {
  if (drag.frame !== undefined) cancelAnimationFrame(drag.frame);
  drag.source.style.opacity = "";
  drag.marker?.removeAttribute("data-drop");
}

// A pointer handle works in desktop webviews that reserve native drag/drop for
// file imports. Reorder only on release, so cancelling never needs a rollback.
export function OrderHandle({ name, move }: { name: string; move: (index: number) => void }) {
  const { t } = useI18n();
  const drag = useRef<Drag | null>(null);
  const [active, setActive] = useState(false);
  useEffect(() => {
    if (!active) return;
    const cancel = () => {
      if (drag.current) clear(drag.current);
      drag.current = null;
      setActive(false);
    };
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") cancel(); };
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape);
      if (drag.current) clear(drag.current);
    };
  }, [active]);
  return (
    <button type="button" aria-label={t("sidebar.reorder", { name })} title={t("sidebar.dragHint")}
      className="row-tools order-handle flex h-7 w-4 shrink-0 cursor-grab touch-none items-center text-muted select-none active:cursor-grabbing"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || !["ArrowUp", "ArrowDown"].includes(event.key)) return;
        event.preventDefault();
        const source = event.currentTarget.closest<HTMLElement>("[data-order]")!;
        move(Number(source.dataset.order) + (event.key === "ArrowDown" ? 1 : -1));
      }}
      onPointerDown={(event) => {
        if (event.button !== 0 || drag.current) return;
        const handle = event.currentTarget;
        const source = handle.closest<HTMLElement>("[data-order]")!;
        const scroll = handle.closest<HTMLElement>("[data-sidebar-scroll]")!;
        const current: Drag = { pointerId: event.pointerId, source, y: event.clientY };
        drag.current = current;
        handle.setPointerCapture(event.pointerId);
        source.style.opacity = "0.55";
        setActive(true);
        const update = () => {
          const { top, bottom } = scroll.getBoundingClientRect();
          if (current.y < top + 20) scroll.scrollTop -= 8;
          if (current.y > bottom - 20) scroll.scrollTop += 8;
          const rows = Array.from(source.parentElement!.querySelectorAll<HTMLElement>(":scope > [data-order]"));
          const from = Number(source.dataset.order);
          let target = 0;
          for (const row of rows) {
            if (row === source) continue;
            const bounds = row.getBoundingClientRect();
            if (current.y > bounds.top + bounds.height / 2) target++;
          }
          current.marker?.removeAttribute("data-drop");
          current.marker = from === target ? undefined : rows[target];
          if (current.marker) current.marker.dataset.drop = target < from ? "before" : "after";
        };
        current.update = update;
        const tick = () => {
          update();
          current.frame = requestAnimationFrame(tick);
        };
        tick();
      }}
      onPointerMove={(event) => {
        if (drag.current && drag.current.pointerId === event.pointerId) drag.current.y = event.clientY;
      }}
      onPointerUp={(event) => {
        const current = drag.current;
        if (!current || current.pointerId !== event.pointerId) return;
        current.y = event.clientY;
        current.update?.();
        if (current.marker) move(Number(current.marker.dataset.order));
        clear(current);
        drag.current = null;
        setActive(false);
      }}
      onLostPointerCapture={(event) => {
        if (drag.current?.pointerId === event.pointerId) {
          clear(drag.current);
          drag.current = null;
          setActive(false);
        }
      }}>
      <GripVertical className="size-3.5" aria-hidden="true" />
    </button>
  );
}
