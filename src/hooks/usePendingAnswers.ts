import { useLayoutEffect, useState } from "react";

import type { PendingRequest } from "../lib/ipc";
import { useThreadStore } from "../stores/threadStore";

type Value = string | boolean | string[];
type Fields = Record<string, Value>;
type Group = "selected" | "other" | "form";
type Entry = { threadId: string; groups: Partial<Record<Group, Fields>> };

// Request ids are scoped to a Codex process and can be reused after resume.
// Keep answers only while the same request remains in the live replica.
const answers = new Map<string, Entry>();

export function requestKey(threadId: string, request: PendingRequest) {
  return JSON.stringify([threadId, request.requestId, request.createdAt, request.kind]);
}

useThreadStore.subscribe(({ threads }, previous) => {
  for (const [key, { threadId }] of answers) {
    const pending = threads[threadId]?.snapshot.pendingRequests;
    if (pending === previous.threads[threadId]?.snapshot.pendingRequests) continue;
    if (!pending?.some((request) => requestKey(threadId, request) === key)) answers.delete(key);
  }
});

export function forgetAnswers(key: string) {
  answers.delete(key);
}

export function usePendingAnswers<T extends Fields>(
  key: string, threadId: string, group: Group, initial: T, sensitive: string[],
) {
  const [values, setValues] = useState<T>(() => ({
    ...initial, ...answers.get(key)?.groups[group],
  }));
  useLayoutEffect(() => {
    if (!threadId) return;
    const retained = Object.fromEntries(Object.entries(values).filter(([id]) => !sensitive.includes(id)));
    const entry = answers.get(key) ?? { threadId, groups: {} };
    entry.groups[group] = retained;
    answers.set(key, entry);
  }, [group, key, sensitive, threadId, values]);
  return [values, setValues] as const;
}
