import { FileText, Folder, Slash, Sparkles } from "lucide-react";
import type { useComposerCompletion } from "../hooks/useComposerCompletion";
import { useI18n } from "../i18n";
import { cn } from "../lib/cn";
import { Spinner } from "./ui/Status";

export function ComposerSuggestions({ menu }: { menu: ReturnType<typeof useComposerCompletion> }) {
  const { t } = useI18n();
  if (!menu.visible) return null;
  const file = menu.token?.trigger === "@";
  return (
    <div className="absolute bottom-full left-0 right-0 z-30 mb-2 overflow-hidden rounded-xl border border-line bg-panel shadow-[var(--shadow)]">
      <div className="flex items-center justify-between border-b border-line px-3 py-1.5 text-[10px] font-medium uppercase tracking-[0.06em] text-muted">
        <span>{menu.title}</span>
        {menu.loading && <Spinner className="h-3 w-3" />}
      </div>
      <div className="max-h-[min(14rem,30vh)] overflow-y-auto p-1">
        {menu.choices.length === 0 && (
          <div className="px-2.5 py-2 text-xs text-muted" role="status">
            {menu.loading ? t(file ? "composer.mentionLoading" : "common.loading")
              : menu.failed ? t("command.loadFailed") : t(file ? "composer.mentionEmpty" : "command.empty")}
          </div>
        )}
        {menu.choices.map((row, i) => {
          const Icon = file ? (row.directory ? Folder : FileText) : menu.token?.trigger === "/" ? Slash : Sparkles;
          return (
            <button key={row.insertion + i} ref={i === menu.active ? menu.selected : null}
              type="button" title={row.location ?? row.description}
              onMouseDown={(event) => event.preventDefault()} onClick={() => menu.choose(row)}
              onMouseMove={() => menu.setIndex(i)}
              className={cn("flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs",
                i === menu.active ? "bg-accent-soft text-accent-ink" : "text-ink-soft hover:bg-panel-2")}>
              <Icon className="h-3.5 w-3.5 shrink-0" aria-hidden />
              <span className={cn("min-w-0 flex-1", !file && "flex items-baseline gap-3")}>
                <span className="block truncate font-mono">{row.label}</span>
                {row.description && <span className="block truncate text-muted" title={row.description}>{row.description}</span>}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
