import { createContext, useContext } from "react";
import { FileDown } from "lucide-react";

import type { MenuAction } from "../components/ui/Menu";
import { useI18n } from "../i18n";

export interface ExportTarget {
  threadId: string;
  title: string;
}

export const ThreadExportContext = createContext<{
  request: (target: ExportTarget) => void;
  open: boolean;
} | null>(null);

export function useThreadExport() {
  const request = useContext(ThreadExportContext)?.request;
  const { t } = useI18n();
  return (threadId: string, title: string): MenuAction => ({
    id: "export",
    icon: FileDown,
    label: t("export.title"),
    disabled: !request,
    onSelect: () => request?.({ threadId, title }),
  });
}
