import type { SearchHit } from "./ipc";

// Work on the rendered Markdown tree before React creates the DOM. Match
// across emphasis, links and inline code, but leave generated UI (including
// the code language label, footnote heading and backlinks) out of the count.
type Node = {
  type: string;
  value?: string;
  tagName?: string;
  properties?: Record<string, unknown>;
  children?: Node[];
};

const compact = (text: string) => text.replace(/\s/gu, "");
const textNode = (value: string): Node => ({ type: "text", value });

export function highlightMatch(hit: SearchHit) {
  return () => (tree: unknown) => {
    const runs: { node: Node; start: number; value: string }[] = [];
    let visible = "";
    function read(node: Node) {
      if (node.properties?.dataFootnoteBackref != null || node.properties?.id === "footnote-label") return;
      const value = node.type === "text" || node.type === "raw" ? node.value
        : node.tagName === "img" ? String(node.properties?.alt ?? "") : undefined;
      if (value) {
        runs.push({ node, start: visible.length, value });
        visible += compact(value);
      }
      node.children?.forEach(read);
    }
    read(tree as Node);
    const needle = compact(hit.excerpt.text);
    const from = hit.compactStart;
    if (!needle || !visible.startsWith(needle, from)) return;
    const to = from + needle.length;
    for (const { node, start, value } of runs) {
      if (start >= to) break;
      if (start + compact(value).length <= from) continue;
      let index = start;
      let first = -1;
      let last = -1;
      for (let i = 0; i < value.length && index < to; i++) {
        if (/\s/u.test(value[i])) continue;
        if (index++ < from) continue;
        if (first < 0) first = i;
        last = i + 1;
      }
      if (first < 0) continue;
      const children: Node[] = [];
      if (first) children.push(textNode(value.slice(0, first)));
      children.push({ type: "element", tagName: "mark", properties: {}, children: [textNode(value.slice(first, last))] });
      if (last < value.length) children.push(textNode(value.slice(last)));
      Object.assign(node, { type: "element", tagName: "span", value: undefined, properties: {}, children });
    }
  };
}
