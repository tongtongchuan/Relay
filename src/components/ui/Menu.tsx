import { cloneElement, isValidElement, useLayoutEffect, useRef, useState, type ReactElement } from "react";
import { createPortal } from "react-dom";
import { Check, type LucideIcon } from "lucide-react";

import { cn } from "../../lib/cn";
import type { ButtonProps } from "./Button";

export interface MenuAction {
  id: string;
  label: string;
  title?: string;
  icon?: LucideIcon | ReactElement;
  danger?: boolean;
  disabled?: boolean;
  separatorBefore?: boolean;
  shortcut?: string;
  onSelect: () => void;
}

export function MenuItems({
  items,
  onSelect,
  className,
  label,
  selectedId,
}: {
  items: MenuAction[];
  onSelect?: () => void;
  className?: string;
  label?: string;
  selectedId?: string;
}) {
  const isChoice = selectedId !== undefined;
  const typeahead = useRef({ prefix: "", time: 0 });
  const rows = items.map((item) => {
    const Icon = item.icon;
    const checked = isChoice ? item.id === selectedId : undefined;
    return (
      <div key={item.id}>
        {item.separatorBefore ? <hr aria-hidden="true" className="mx-2 my-1 border-line" /> : null}
        <button
          type="button"
          title={item.title}
          role={isChoice ? "menuitemradio" : "menuitem"}
          aria-checked={checked}
          tabIndex={isChoice ? -1 : undefined}
          disabled={item.disabled}
          onClick={() => {
            if (item.disabled) return;
            onSelect?.();
            item.onSelect();
          }}
          className={cn(
            "flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-[13px] transition-colors disabled:cursor-not-allowed disabled:opacity-45",
            item.danger
              ? "text-danger hover:bg-danger-soft"
              : "text-ink-soft hover:bg-panel-2 hover:text-ink",
            isChoice && "min-h-8.5 gap-2.5 focus-visible:bg-panel-2 focus-visible:outline-offset-[-2px] aria-checked:font-semibold aria-checked:text-ink",
          )}
        >
          {isValidElement(Icon) ? Icon : Icon && (
            <Icon className="size-3.5 shrink-0" aria-hidden="true" />
          )}
          <span className={cn("min-w-0 flex-1", isChoice ? "wrap-anywhere" : "truncate")}>{item.label}</span>
          {checked && <Check className="size-4 shrink-0" aria-hidden="true" />}
          {item.shortcut ? (
            <span className="text-[10px] text-muted-2">{item.shortcut}</span>
          ) : null}
        </button>
      </div>
    );
  });

  return (
    <div
      role="menu"
      aria-label={label}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        const printable = isChoice && event.key.length === 1 && event.key !== " " &&
          !event.metaKey && !event.ctrlKey && !event.altKey;
        if (!printable && !["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
        event.preventDefault();
        const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button:enabled"));
        if (printable) {
          const { prefix, time } = typeahead.current;
          const query = (event.timeStamp - time < 700 ? prefix : "") + event.key.toLowerCase();
          typeahead.current = { prefix: query, time: event.timeStamp };
          buttons.find((button) => button.textContent?.toLowerCase().startsWith(query))?.focus();
          return;
        }
        typeahead.current.prefix = "";
        const current = buttons.indexOf(event.target as HTMLButtonElement);
        const step = event.key === "ArrowDown" ? 1 : -1;
        const next = (current + step + buttons.length) % buttons.length;
        if (event.key === "Home") buttons[0]?.focus();
        else if (event.key === "End") buttons.at(-1)?.focus();
        else buttons[next]?.focus();
      }}
      className={cn(
        "max-h-[calc(100dvh-16px)] min-w-48 overflow-y-auto overscroll-contain rounded-xl border border-line bg-panel p-1.5 text-ink shadow-[var(--shadow)]",
        isChoice && "flex max-h-[min(32rem,65dvh)] w-max min-w-56 max-w-[min(22rem,calc(100vw-16px))] flex-col overflow-y-hidden",
        className,
      )}
    >
      {isChoice ? (
        <>
          <div aria-hidden="true" className="px-2.5 py-1.5 text-xs font-semibold text-muted">
            {label}
          </div>
          <div role="group" aria-label={label} className="min-h-0 overflow-y-auto overscroll-contain">
            {rows}
          </div>
        </>
      ) : rows}
    </div>
  );
}

export function DropdownMenu({
  trigger,
  items,
  onOpen,
  align = "right",
  label,
  menuClassName,
  selectedId,
}: {
  trigger: ReactElement<ButtonProps>;
  items: MenuAction[];
  onOpen?: () => void;
  align?: "left" | "right";
  label?: string;
  menuClassName?: string;
  selectedId?: string;
}) {
  const [portal, setPortal] = useState<HTMLElement | null>(null);
  const open = portal !== null;
  const disabled = trigger.props.disabled || trigger.props["aria-disabled"] === true;
  const containerRef = useRef<HTMLDivElement>(null);
  const popupRef = useRef<HTMLDivElement>(null);

  const openMenu = (anchor: HTMLElement) => {
    if (disabled || open) return;
    // Stay in the owning dialog's stacking context and focus scope, outside its scroll area.
    setPortal(anchor.closest<HTMLElement>('[role="dialog"]') ?? document.body);
    onOpen?.();
  };

  useLayoutEffect(() => {
    const container = containerRef.current;
    const popup = popupRef.current;
    if (!open || !container || !popup) return;
    const anchor = container.getBoundingClientRect();
    const { width, height } = popup.getBoundingClientRect();
    const x = align === "right" ? anchor.right - width : anchor.left;
    const below = anchor.bottom + 6;
    const above = anchor.top - height - 6;
    const y = below + height > window.innerHeight - 8 && above >= 8 ? above : below;
    popup.style.left = `${Math.max(8, Math.min(x, window.innerWidth - width - 8))}px`;
    popup.style.top = `${Math.max(8, Math.min(y, window.innerHeight - height - 8))}px`;
    if (!popup.contains(document.activeElement)) {
      const initial = popup.querySelector<HTMLButtonElement>('button[aria-checked="true"]:enabled')
        ?? popup.querySelector<HTMLButtonElement>("button:enabled");
      initial?.focus({ preventScroll: true });
      initial?.scrollIntoView({ block: "nearest" });
    }

    const dismissOutside = (event: Event) => {
      if (event.target instanceof Node && (container.contains(event.target) || popup.contains(event.target))) return;
      setPortal(null);
    };
    const onScroll = (event: Event) => {
      if (!(event.target instanceof Node) || !event.target.contains(container)) return;
      const next = container.getBoundingClientRect();
      if (next.x !== anchor.x || next.y !== anchor.y) setPortal(null);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
      if (event.key === "Escape" || event.key === "Tab") {
        // Tab continues from the trigger so the dialog can wrap focus at its edges.
        if (event.key === "Escape") event.preventDefault();
        setPortal(null);
        container.querySelector("button")?.focus({ preventScroll: true });
      }
    };
    document.addEventListener("pointerdown", dismissOutside);
    document.addEventListener("focusin", dismissOutside);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", dismissOutside);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", dismissOutside);
      document.removeEventListener("focusin", dismissOutside);
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", dismissOutside);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open, align, items.length]);

  return (
    <div ref={containerRef} className="inline-flex min-w-0">
      {cloneElement(trigger, {
        "aria-label": trigger.props["aria-label"] ?? label,
        "aria-haspopup": "menu",
        "aria-expanded": open,
        onKeyDown: (event) => {
          if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            event.preventDefault();
            openMenu(event.currentTarget);
          }
        },
        onClick: (event) => {
          event.stopPropagation();
          if (open) setPortal(null);
          else openMenu(event.currentTarget);
        },
      })}
      {portal && createPortal(
        <div ref={popupRef} className={cn("fixed z-40", menuClassName)}>
          <MenuItems
            label={label}
            items={items}
            selectedId={selectedId}
            onSelect={() => {
              setPortal(null);
              containerRef.current?.querySelector("button")?.focus({ preventScroll: true });
            }}
          />
        </div>,
        portal,
      )}
    </div>
  );
}
