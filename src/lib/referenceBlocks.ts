import { REFERENCE_HEADERS, REFERENCE_LANGUAGE } from "./ipc";

// Split complete Relay blocks before Markdown parsing. An unfinished code
// fence in a question must not swallow the excerpts that follow it.
function splitUserMessage(text: string) {
  const parts: { text: string; reference: boolean }[] = [];
  const lines = text.split("\n");
  let start = 0;
  for (let index = 0; index < lines.length; index++) {
    const opening = lines[index].trimEnd();
    if (!opening.endsWith(REFERENCE_LANGUAGE)) continue;
    const fence = opening.slice(0, -REFERENCE_LANGUAGE.length);
    if (!/^`{3,}$/.test(fence)) continue;
    const header = lines[index + 1]?.trimEnd();
    if (!REFERENCE_HEADERS.some((value) => header === value)) continue;
    let end = index + 2;
    while (end < lines.length && lines[end].trimEnd() !== fence) end++;
    if (end === lines.length) break;
    if (index > start) parts.push({ text: lines.slice(start, index).join("\n"), reference: false });
    parts.push({ text: lines.slice(index + 1, end).join("\n"), reference: true });
    start = end + 1;
    index = end;
  }
  if (start && start < lines.length) parts.push({ text: lines.slice(start).join("\n"), reference: false });
  return parts;
}

// Use the same GFM parser for each question and keep the resulting nodes
// in one tree so Find can highlight any of the original fragments.
export function referenceBlocks(text: string) {
  const parts = splitUserMessage(text);
  return function (this: { parse: (text: string) => unknown }) {
    return (tree: { children: unknown[] }) => {
      if (!parts.length) return;
      tree.children = parts.flatMap((part) => part.reference ? [{
        type: "code", lang: REFERENCE_LANGUAGE, value: part.text,
        data: { hProperties: { "data-reference-block": true } },
      }] : (this.parse(part.text) as { children: unknown[] }).children);
    };
  };
}
