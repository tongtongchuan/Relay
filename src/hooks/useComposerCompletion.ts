import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useQuery } from "@tanstack/react-query";

import { commands, completionAt } from "../lib/composerCommands";
import type { ConversationTarget } from "../lib/ipc";
import { useIpc } from "../lib/ipc/context";
import { useI18n } from "../i18n";

interface Choice {
  label: string;
  description?: string;
  insertion: string;
  location?: string;
  directory?: boolean;
}

export function useComposerCompletion(
  target: ConversationTarget, folderRevision: number | undefined, canSearch: boolean,
  project: boolean, multiRoot: boolean, insert: (text: string, start: number, end: number) => void,
) {
  const { t } = useI18n();
  const ipc = useIpc();
  const [token, setToken] = useState<ReturnType<typeof completionAt>>(null);
  const [index, setIndex] = useState(0);
  const [fileQuery, setFileQuery] = useState<string | null>(null);
  const selected = useRef<HTMLButtonElement>(null);
  const query = token?.query ?? "";
  const trigger = token?.trigger;

  useEffect(() => {
    if (trigger !== "@") return;
    const timer = setTimeout(() => setFileQuery(query), 160);
    return () => clearTimeout(timer);
  }, [trigger, query]);

  const files = useQuery({
    queryKey: ["composerFiles", target, folderRevision, fileQuery],
    enabled: trigger === "@" && fileQuery !== null && fileQuery === query,
    queryFn: () => ipc.filesSearch(target, query),
    retry: false,
    gcTime: 0,
  });
  const skills = useQuery({
    queryKey: ["composerSkills", target, folderRevision],
    enabled: trigger === "$",
    queryFn: () => ipc.composerInspect(target, "skills"),
    staleTime: 30000, retry: false,
  });
  const loading = trigger === "@" ? fileQuery !== query || files.isFetching
    : trigger === "$" && skills.isFetching;
  const failed = trigger === "@" ? files.isError : trigger === "$" && skills.isError;
  const title = t(trigger === "@" ? "composer.mentionFiles" :
    trigger === "$" ? "command.skills" : "command.title");
  const choices: Choice[] = [];
  if (trigger === "/") {
    const filter = query.toLowerCase();
    for (const command of commands) {
      if (!command.includes(filter)) continue;
      choices.push({ label: "/" + command, insertion: "/" + command, description: t("command." + command) });
    }
  } else if (trigger === "$" && skills.data?.kind === "skills") {
    for (const skill of skills.data.skills) {
      if (skill.name.toLowerCase().includes(query.toLowerCase())) {
        choices.push({ label: "$" + skill.name, insertion: "$" + skill.name, description: skill.description });
      }
    }
  } else if (trigger === "@" && !loading && files.data) {
    const roots = multiRoot || new Set(files.data.map((file) => file.root)).size > 1;
    for (const file of files.data.slice(0, 12)) {
      const path = project ? file.absolutePath : file.path;
      const escaped = /[\s"]/u.test(path) ? '"' + path.replaceAll('"', '\\"') + '"' : path;
      choices.push({ label: file.path, directory: file.matchType === "directory",
        location: file.absolutePath || file.root + "/" + file.path,
        description: roots ? file.root : undefined, insertion: "@" + escaped });
    }
  }

  const active = index < choices.length ? index : 0;
  const count = choices.length;
  useEffect(() => { selected.current?.scrollIntoView?.({ block: "nearest" }); }, [active, count]);

  function update(text: string, caret: number) {
    const next = completionAt(text, caret, canSearch);
    setToken(next);
    if (next?.trigger !== "@") setFileQuery(null);
    setIndex(0);
  }
  function choose(choice: Choice) {
    if (!token) return;
    insert(choice.insertion, token.start, token.end);
    setToken(null);
  }
  function handleKey(event: KeyboardEvent<HTMLTextAreaElement>) {
    if (!token) return false;
    if (event.key === "Escape") {
      event.stopPropagation();
      setToken(null);
    } else if (count && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      setIndex((active + count + (event.key === "ArrowDown" ? 1 : -1)) % count);
    } else if ((event.key === "Enter" || event.key === "Tab") && !event.shiftKey) {
      if (loading) return true;
      if (event.metaKey || event.ctrlKey) return false;
      // Exact slash commands execute on Enter. Unknown commands and absolute
      // paths follow normal text delivery when there is no candidate.
      if (event.key === "Enter" && trigger === "/" && choices[active]?.insertion === "/" + query) return false;
      if (!count) return false;
      choose(choices[active]);
    } else return false;
    return true;
  }
  return { token, title, loading, failed, choices, selected, active, choose, update,
    visible: !!token && (trigger !== "/" || count > 0), setIndex, handleKey, close: () => setToken(null) };
}
