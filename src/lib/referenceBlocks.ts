import { REFERENCE_HEADERS, REFERENCE_LANGUAGE } from "./ipc";

// Match Rust's Unicode White_Space plus BOM. JS trimEnd omits U+0085.
function delimiter(line: string) {
  let end = line.length;
  while (end && /[\p{White_Space}\uFEFF]/u.test(line[end - 1])) end--;
  return line.slice(0, end);
}

function splitUserMessage(text: string) {
  const parts: { text: string; reference: boolean }[] = [];
  const lines = text.split(/\r?\n/);
  // Pair each closer with the nearest matching opener. An incomplete
  // pasted opener cannot consume a later block, even at the same width.
  const closers = new Map<number, number>();
  const blocks: { start: number; end: number }[] = [];
  for (let index = lines.length - 1; index >= 0; index--) {
    const line = delimiter(lines[index]);
    if (/^`{3,}$/.test(line)) {
      closers.set(line.length, index);
      continue;
    }
    if (!line.endsWith(REFERENCE_LANGUAGE)) continue;
    const fence = line.slice(0, -REFERENCE_LANGUAGE.length);
    const end = closers.get(fence.length);
    if (end == null || !/^`{3,}$/.test(fence)) continue;
    const header = delimiter(lines[index + 1]);
    if (!REFERENCE_HEADERS.some((value) => header === value)) continue;
    blocks.push({ start: index, end });
    closers.delete(fence.length);
  }
  let cursor = 0;
  for (const { start, end } of blocks.reverse()) {
    if (start < cursor) continue; // An example inside a longer reference.
    if (start > cursor) parts.push({ text: lines.slice(cursor, start).join("\n"), reference: false });
    parts.push({ text: lines.slice(start + 1, end).join("\n"), reference: true });
    cursor = end + 1;
  }
  if (cursor && cursor < lines.length) parts.push({ text: lines.slice(cursor).join("\n"), reference: false });
  return parts;
}

// Call only with the count of exact links verified by Relay. A copied
// Markdown fence without an attributable source stays in the draft as text.
export function withoutSentReferences(text: string, count: number) {
  if (!count) return text;
  const parts = splitUserMessage(text);
  if (parts.filter((part) => part.reference).length !== count) return null;
  return parts.flatMap((part, index) => {
    if (part.reference) return [];
    // splitUserMessage consumes one line break around a block. The
    // composer inserts two. Keep all remaining indentation and spaces.
    let value = part.text;
    if (parts[index - 1]?.reference) value = value.replace(/^\n/, "");
    if (parts[index + 1]?.reference) value = value.replace(/\n$/, "");
    return value ? [value] : [];
  }).join("\n\n");
}

type MarkdownNode = { type: string; identifier?: string; children?: MarkdownNode[] };

// GFM numbers notes after combining the trees. Keep identifiers local to
// each queued question so reusing a label cannot replace an earlier note.
function scopeLabels(node: MarkdownNode, scope: number) {
  if (node.identifier != null) node.identifier = scope + "-" + node.identifier;
  node.children?.forEach((child) => scopeLabels(child, scope));
}

export function referenceBlocks(text: string) {
  const parts = splitUserMessage(text);
  return function (this: { parse: (text: string) => unknown }) {
    return (tree: { children: unknown[] }) => {
      if (!parts.length) return;
      tree.children = parts.flatMap((part, index) => {
        if (part.reference) return [{
          type: "code", lang: REFERENCE_LANGUAGE, value: part.text,
          data: { hProperties: { "data-reference-block": true } },
        }];
        const question = this.parse(part.text) as MarkdownNode;
        scopeLabels(question, index);
        return question.children ?? [];
      });
    };
  };
}
