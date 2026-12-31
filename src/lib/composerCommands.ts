export const commands = [
  "goal", "plan", "compact", "model", "permissions",
  "status", "skills", "mcp", "new", "fork",
] as const;
export type Command = typeof commands[number];

export function parseCommand(text: string) {
  const match = /^\s*\/(\w+)(?=\s|$)([\s\S]*)$/.exec(text);
  if (!match) return null;
  const name = commands.find((item) => item === match[1]);
  return name ? { name, argument: match[2].trim(), tail: match[2] } : null;
}

export function completionAt(text: string, caret: number, canSearch: boolean) {
  const before = text.slice(0, caret);
  const token = /^\s*(\/[a-z]*)$/i.exec(before)?.[1] ?? /(?:^|\s)([@$][^\s@$]*)$/.exec(before)?.[1];
  if (!token || (token[0] === "@" && !canSearch)) return null;
  return { trigger: token[0], query: token.slice(1), start: caret - token.length, end: caret };
}
