import appIcon from "../../../app-icon.svg?inline";
import { cn } from "../../lib/cn";

export function RelayMark({ className }: { className?: string }) {
  return <img src={appIcon} alt="" className={cn("size-7 shrink-0", className)} />;
}
