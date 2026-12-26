import { useEffect, useRef } from "react";
import { ChevronDown, ChevronUp, Search, X } from "lucide-react";
import type { useFind } from "../hooks/useSearch";
import { useI18n } from "../i18n";
import { Button } from "./ui/Button";

export function FindBar({ find }: { find: ReturnType<typeof useFind> }) {
  const { t } = useI18n();
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, [find.request]);
  return (
    <div role="search" className="thread-column flex shrink-0 items-center justify-end gap-1 py-1.5"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key === "Escape") find.close();
        else if (event.key === "Enter" && event.target === input.current) find.move(event.shiftKey ? -1 : 1);
        else return;
        event.preventDefault();
      }}>
      <label className="flex min-w-0 items-center gap-2 rounded-lg border border-line bg-panel px-2 focus-within:border-accent">
        <Search className="size-3.5 text-muted" aria-hidden />
        <input ref={input} value={find.text} aria-label={t("search.find")} placeholder={t("search.find")}
          onChange={(event) => find.change(event.target.value)} className="h-8 min-w-0 bg-transparent text-sm outline-none" />
        <span className="whitespace-nowrap text-xs text-muted tabular-nums" role="status">
          {find.failed ? t("search.failed") : find.pending ? t("common.loading") : find.text.trim()
            ? find.total ? `${find.current + 1} / ${find.total}` : t("search.none") : null}
        </span>
      </label>
      {find.failed && <Button size="sm" onClick={() => void find.retry()}>{t("common.retry")}</Button>}
      <Button size="icon-sm" variant="ghost" aria-label={t("search.previous")} disabled={!find.total} onClick={() => find.move(-1)}>
        <ChevronUp className="size-4" aria-hidden />
      </Button>
      <Button size="icon-sm" variant="ghost" aria-label={t("search.next")} disabled={!find.total} onClick={() => find.move(1)}>
        <ChevronDown className="size-4" aria-hidden />
      </Button>
      <Button size="icon-sm" variant="ghost" aria-label={t("common.close")} onClick={find.close}>
        <X className="size-4" aria-hidden />
      </Button>
    </div>
  );
}
