import { Check, Copy } from "lucide-react";
import { useEffect, useState } from "react";

import { useI18n } from "../../i18n";
import { useAppStore } from "../../stores/appStore";
import { Button } from "./Button";

export function CopyButton({ text, label }: { text: string; label: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(timer);
  }, [copied]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      useAppStore.getState().showToast(t("common.copyFailed"), "error");
    }
  };
  return (
    <Button
      variant="ghost"
      size="icon-sm"
      className="text-muted"
      aria-label={copied ? t("onboarding.copied") : label}
      title={label}
      onClick={() => void copy()}
    >
      {copied ? <Check className="size-4 text-success" /> : <Copy className="size-[15px]" />}
    </Button>
  );
}
