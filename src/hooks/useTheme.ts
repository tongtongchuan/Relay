import { useEffect, useState } from "react";

import type { Theme } from "../lib/ipc";

export type ResolvedTheme = "light" | "dark";

function systemTheme(): ResolvedTheme {
  if (typeof window === "undefined" || !window.matchMedia) return "light";
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function applyTheme(theme: Theme | undefined, resolved?: ResolvedTheme): ResolvedTheme {
  const actual = theme === "system" || !theme ? (resolved ?? systemTheme()) : theme;
  if (typeof document !== "undefined") {
    document.documentElement.dataset.theme = actual;
    document.documentElement.style.colorScheme = actual;
  }
  return actual;
}

export function useTheme(theme: Theme | undefined): ResolvedTheme {
  const [systemPreference, setSystemPreference] = useState<ResolvedTheme>(() => systemTheme());
  const resolved: ResolvedTheme =
    theme === "light" || theme === "dark" ? theme : systemPreference;

  useEffect(() => {
    applyTheme(theme, resolved);
  }, [theme, resolved]);

  useEffect(() => {
    if (theme && theme !== "system") return;
    if (typeof window === "undefined" || !window.matchMedia) return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => {
      setSystemPreference(media.matches ? "dark" : "light");
    };
    media.addEventListener?.("change", onChange);
    return () => media.removeEventListener?.("change", onChange);
  }, [theme]);

  return resolved;
}
