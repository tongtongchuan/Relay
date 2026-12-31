import type { useDeletionReview, useRecoverUnsent } from "../hooks/useDeletionReview";
import { useI18n } from "../i18n";
import { errorMessage } from "../lib/errors";
import { Button } from "./ui/Button";
import { CopyButton } from "./ui/CopyButton";

export function UnsentReview({ review, recovery }: {
  review: ReturnType<typeof useDeletionReview>;
  recovery?: ReturnType<typeof useRecoverUnsent>;
}) {
  const { t } = useI18n();
  if (review.busy) return <p className="text-xs text-warning">{t("sidebar.archiveRunning")}</p>;
  if (review.pending) return <p role="status" className="text-xs text-muted">{t("app.loading")}</p>;
  if (review.error) return (
    <div className="text-xs text-danger">
      {errorMessage(review.error, t)}
      <Button size="xs" onClick={review.retry}>{t("common.retry")}</Button>
    </div>
  );
  if (!review.unsent) return null;
  const [drafts, queue] = review.content ?? [[], []];
  const rows = [
    ...drafts.map(({ input }) => ({ input, label: t("sidebar.draft") })),
    ...queue.map((input) => ({ input, label: t("sidebar.unsentQueue") })),
  ];
  return (
    <div className="mt-3 space-y-2 text-xs">
      <p className="text-warning">{t("sidebar.unsentWarning")}</p>
      {recovery && !!rows.length && <>
        {rows.map(({ label, input }, index) => {
          const text = [input.text, ...input.attachments.map((file) => file.path),
            ...(input.references ?? []).map((reference) => reference.text)].filter(Boolean).join("\n\n");
          return (
            <div key={index} className="rounded-lg border border-line bg-panel-2 p-2">
              <div className="flex items-center justify-between">
                {label}
                <CopyButton text={text} label={t("sidebar.copyUnsent")} />
              </div>
              <pre className="max-h-40 overflow-y-auto whitespace-pre-wrap break-all">{text}</pre>
            </div>
          );
        })}
        {recovery.isSuccess
          ? <p role="status" className="text-success">{t("sidebar.unsentSaved")}</p>
          : <Button size="sm" disabled={recovery.isPending} onClick={() => recovery.mutate()}>
              {t("sidebar.saveUnsent")}
            </Button>}
        {recovery.error && <p role="alert" className="text-danger">{errorMessage(recovery.error, t)}</p>}
      </>}
    </div>
  );
}
