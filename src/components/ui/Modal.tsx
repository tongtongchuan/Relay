import { useEffect, useId, useRef, type ReactNode } from "react";
import { X } from "lucide-react";

import { cn } from "../../lib/cn";
import { Button } from "./Button";

export interface ModalProps {
  open: boolean;
  onClose?: () => void;
  title?: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  size?: "sm" | "md" | "lg" | "xl";
  closeOnBackdrop?: boolean;
  closeLabel?: string;
  className?: string;
}

// A later dialog may cover an editor without unmounting it.
const dialogs: HTMLElement[] = [];

const sizes = {
  sm: "max-w-md",
  md: "max-w-xl",
  lg: "max-w-3xl",
  xl: "max-w-5xl",
};

export function Modal({
  open,
  onClose,
  title,
  description,
  children,
  footer,
  size = "md",
  closeOnBackdrop = true,
  closeLabel = "Close",
  className,
}: ModalProps) {
  const titleId = useId();
  const descriptionId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);

  useEffect(() => {
    onCloseRef.current = onClose;
  });

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!open || !dialog) return;
    dialogs.push(dialog);
    const topmost = () => dialogs.at(-1) === dialog;
    const focusableElements = (): HTMLElement[] => {
      return Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])',
        ),
      ).filter(
        (element) =>
          element.tabIndex >= 0 && !element.matches(":disabled") &&
          !element.hasAttribute("hidden") &&
          element.getAttribute("aria-hidden") !== "true",
      );
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (!topmost() || event.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
      if (event.key === "Escape" && onCloseRef.current) {
        event.preventDefault();
        event.stopImmediatePropagation();
        onCloseRef.current();
        return;
      }
      if (event.key === "Tab") {
        const focusable = focusableElements();
        if (focusable.length === 0) {
          event.preventDefault();
          dialogRef.current?.focus();
          return;
        }
        const active = document.activeElement as HTMLElement | null;
        const index = active ? focusable.indexOf(active) : -1;
        if (event.shiftKey) {
          if (index <= 0) {
            event.preventDefault();
            focusable[focusable.length - 1]?.focus();
          }
        } else if (index === -1 || index === focusable.length - 1) {
          event.preventDefault();
          focusable[0]?.focus();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    const previouslyFocused = document.activeElement as HTMLElement | null;
    queueMicrotask(() => {
      if (topmost()) (dialog.querySelector<HTMLElement>("[data-autofocus]") ?? dialog).focus();
    });
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      const restore = topmost();
      dialogs.splice(dialogs.indexOf(dialog), 1);
      if (restore) {
        if (previouslyFocused?.isConnected) previouslyFocused.focus();
        else dialogs.at(-1)?.focus();
      }
    };
  }, [open]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4 backdrop-blur-[1px] relay-fade-in"
      onMouseDown={(event) => {
        if (closeOnBackdrop && event.target === event.currentTarget) onClose?.();
      }}
    >
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={title ? titleId : undefined}
        aria-describedby={description ? descriptionId : undefined}
        tabIndex={-1}
        className={cn(
          "flex max-h-[88vh] w-full flex-col overflow-hidden rounded-2xl bg-panel text-ink shadow-[var(--shadow)] outline-none",
          sizes[size],
          className,
        )}
      >
        {title || onClose ? (
          <div className="flex items-start justify-between gap-4 px-5 pt-5 pb-2">
            <div className="min-w-0">
              {title ? (
                <h2 id={titleId} className="text-[15px] font-semibold tracking-[-0.01em]">
                  {title}
                </h2>
              ) : null}
              {description ? (
                <p id={descriptionId} className="mt-1 text-xs leading-relaxed text-muted">
                  {description}
                </p>
              ) : null}
            </div>
            {onClose ? (
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label={closeLabel}
                onClick={onClose}
                className="-mr-1 -mt-1 shrink-0"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </Button>
            ) : null}
          </div>
        ) : null}
        <div className="min-h-0 flex-1 overflow-auto px-5 py-4">{children}</div>
        {footer ? (
          <div className="flex items-center justify-end gap-2 border-t border-line bg-panel-2/60 px-5 py-3">
            {footer}
          </div>
        ) : null}
      </div>
    </div>
  );
}
