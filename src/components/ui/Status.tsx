import { LoaderCircle } from "lucide-react";

import { cn } from "../../lib/cn";
import type { ThreadLifecycleStatus } from "../../lib/ipc";

export type StatusTone = "neutral" | "accent" | "success" | "warning" | "danger";

export function Badge({
  children,
  tone = "neutral",
  className,
}: {
  children: React.ReactNode;
  tone?: StatusTone;
  className?: string;
}) {
  const tones: Record<StatusTone, string> = {
    neutral: "bg-panel-2 text-muted border-line",
    accent: "bg-accent-soft text-accent-ink border-accent/20",
    success: "bg-success-soft text-success border-success/20",
    warning: "bg-warning-soft text-warning border-warning/20",
    danger: "bg-danger-soft text-danger border-danger/20",
  };
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 rounded-full border px-1.5 py-0.5 text-[10px] font-medium leading-none",
        tones[tone],
        className,
      )}
    >
      {children}
    </span>
  );
}

export function Spinner({ className }: { className?: string }) {
  return <LoaderCircle className={cn("h-4 w-4 animate-spin", className)} aria-hidden="true" />;
}

type Indicator = ThreadLifecycleStatus | "pending" | "pendingSync" | "unread";

const dotColors: Record<Indicator, string> = {
  idle: "bg-muted-2/55",
  starting: "bg-emerald-600",
  running: "bg-emerald-600",
  waitingApproval: "bg-amber-600",
  waitingInput: "bg-amber-600",
  pending: "bg-amber-600",
  pendingSync: "bg-violet-500",
  unread: "bg-blue-500",
  error: "bg-red-500",
  interrupted: "bg-red-500",
};

export function StatusDot({
  status,
  className,
  label,
}: {
  status: Indicator;
  className?: string;
  label?: string;
}) {
  return (
    <span
      role={label ? "img" : undefined}
      aria-hidden={label ? undefined : true}
      title={label}
      aria-label={label}
      className={cn(
        "inline-block size-2 shrink-0 rounded-full",
        dotColors[status],
        (status === "running" || status === "starting") && "relay-pulse",
        className,
      )}
    />
  );
}
