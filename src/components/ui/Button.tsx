import { forwardRef, type ButtonHTMLAttributes } from "react";
import type { LucideIcon } from "lucide-react";

import { cn } from "../../lib/cn";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "subtle";
export type ButtonSize = "xs" | "sm" | "md" | "icon" | "icon-sm";

const variants: Record<ButtonVariant, string> = {
  primary:
    "bg-accent text-panel hover:bg-accent-hover border border-transparent shadow-sm disabled:bg-accent/50",
  secondary:
    "bg-panel text-ink border border-line hover:bg-panel-2 disabled:text-muted",
  ghost: "bg-transparent text-ink-soft hover:bg-panel-2 hover:text-ink border border-transparent",
  subtle:
    "bg-panel-2 text-ink-soft hover:bg-panel-3 hover:text-ink border border-transparent",
  danger:
    "bg-danger text-panel hover:bg-danger/90 border border-transparent shadow-sm disabled:bg-danger/50",
};

const sizes: Record<ButtonSize, string> = {
  xs: "h-7 px-2 text-xs rounded-md",
  sm: "h-8 px-2.5 text-xs rounded-lg",
  md: "h-9 px-3.5 text-sm rounded-lg",
  icon: "h-8 w-8 rounded-lg",
  "icon-sm": "h-7 w-7 rounded-md",
};

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: LucideIcon;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { className, variant = "secondary", size = "md", icon: Icon, children, type = "button", ...props },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      className={cn(
        "inline-flex select-none items-center justify-center gap-1.5 whitespace-nowrap font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-55",
        variants[variant],
        sizes[size],
        className,
      )}
      {...props}
    >
      {Icon ? <Icon className={cn(size === "xs" || size === "sm" ? "h-3.5 w-3.5" : "h-4 w-4")} aria-hidden="true" /> : null}
      {children}
    </button>
  );
});
