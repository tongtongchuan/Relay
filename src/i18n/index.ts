import { useMemo } from "react";

import { useAppStore } from "../stores/appStore";
import type { Language } from "../lib/ipc";
import { en, type TranslationKey } from "./en";
import { zh } from "./zh";

export type ResolvedLanguage = "en" | "zhCn";

export function resolveLanguage(language: Language | undefined): ResolvedLanguage {
  if (language === "en" || language === "zhCn") return language;
  if (typeof navigator !== "undefined" && navigator.language.toLowerCase().startsWith("zh")) {
    return "zhCn";
  }
  return "en";
}

export function localeFor(language: ResolvedLanguage): string {
  return language === "zhCn" ? "zh-CN" : "en-US";
}

export function translate(
  language: ResolvedLanguage,
  key: TranslationKey | (string & {}),
  vars?: Record<string, string | number>,
): string {
  const dict = language === "zhCn" ? zh : en;
  let value = dict[key as TranslationKey] ?? en[key as TranslationKey] ?? key;
  if (vars) {
    for (const [name, replacement] of Object.entries(vars)) {
      value = value.replaceAll(`{${name}}`, String(replacement));
    }
  }
  return value;
}

export function useI18n() {
  const languageSetting = useAppStore((state) => state.settings?.language);
  const language = resolveLanguage(languageSetting);
  return useMemo(
    () => ({
      language,
      locale: localeFor(language),
      t: (key: TranslationKey | (string & {}), vars?: Record<string, string | number>) =>
        translate(language, key, vars),
    }),
    [language],
  );
}
