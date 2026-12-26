import { ArrowLeft, ArrowRight } from "lucide-react";

import { useThreadActions } from "../hooks/useThreadActions";
import { useI18n } from "../i18n";
import { useAppStore } from "../stores/appStore";
import { Button } from "./ui/Button";

export function NavigationButtons() {
  const { t } = useI18n();
  const { travel } = useThreadActions();
  const back = useAppStore((state) => state.back.length > 0 || !!state.activeSubagent);
  const forward = useAppStore((state) => state.forward.length > 0);
  return (
    <div className="flex gap-0.5">
      <Button variant="ghost" size="icon-sm" disabled={!back} onClick={() => travel("back")}
        aria-label={t("navigation.back")} title={t("navigation.back") + " (Alt + ←)"}>
        <ArrowLeft className="size-4" aria-hidden="true" />
      </Button>
      <Button variant="ghost" size="icon-sm" disabled={!forward} onClick={() => travel("forward")}
        aria-label={t("navigation.forward")} title={t("navigation.forward") + " (Alt + →)"}>
        <ArrowRight className="size-4" aria-hidden="true" />
      </Button>
    </div>
  );
}
