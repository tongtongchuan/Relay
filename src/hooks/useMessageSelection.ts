import { useEffect, useState, type RefObject } from "react";
import type { ReferenceSnapshot } from "../lib/ipc";

type Excerpt = Pick<ReferenceSnapshot, "text" | "selection" | "compactStart" | "includeReferenceBlocks">;
const omitted = "[data-quote-ignore], [data-footnote-backref], .footnotes h2, button";

function visible(range: Range, omitReferences: boolean) {
  const fragment = range.cloneContents();
  // GFM adds a separating space for each footnote backlink. It is UI,
  // just like the arrow that follows it.
  for (const link of fragment.querySelectorAll("[data-footnote-backref]")) {
    const previous = link.previousSibling;
    if (previous?.nodeValue?.endsWith(" ")) previous.nodeValue = previous.nodeValue.slice(0, -1);
  }
  fragment.querySelectorAll(omitted).forEach((node) => node.remove());
  if (omitReferences) {
    for (const block of fragment.querySelectorAll("[data-reference-block]")) {
      // Markdown emits a separate newline node between adjacent blocks.
      if (block.previousSibling?.nodeValue === "\n") block.previousSibling.remove();
      else if (block.nextSibling?.nodeValue === "\n") block.nextSibling.remove();
      block.remove();
    }
  }
  // Remove only Markdown's wrapper newlines. Whitespace inside code,
  // including indentation and empty lines, is part of the quotation.
  for (const list of fragment.querySelectorAll("ul, ol, li, blockquote, .footnotes")) {
    if (list.firstChild?.nodeValue === "\n") list.firstChild.remove();
    if (list.lastChild?.nodeValue === "\n") list.lastChild.remove();
  }
  // GFM tables and task state otherwise disappear in textContent. Range
  // cloning keeps partially selected cells, even without their parent row.
  for (const input of fragment.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')) {
    input.replaceWith(input.checked ? "[x]" : "[ ]");
  }
  for (const cell of fragment.querySelectorAll("th, td")) {
    if (cell.previousElementSibling) cell.prepend("\t");
  }
  for (const block of fragment.querySelectorAll("tr, li, p, tbody")) {
    if (block.previousElementSibling && !block.previousSibling?.nodeValue?.endsWith("\n")) block.prepend("\n");
  }
  // remark-breaks normally emits both <br> and a literal newline. A
  // partial range may include only the <br>.
  for (const br of fragment.querySelectorAll("br")) {
    if (!br.nextSibling?.nodeValue?.startsWith("\n")) br.replaceWith("\n");
  }
  return fragment.textContent ?? "";
}

// Whole-message quotations use rendered prose. Copy still uses original Markdown.
export function messageText(row: Element) {
  const body = row.querySelector(".markdown-body");
  if (!body) return "";
  const range = document.createRange();
  range.selectNodeContents(body);
  return visible(range, true);
}

function readSelection(container: HTMLElement) {
  const selection = window.getSelection();
  if (!selection || selection.rangeCount !== 1 || selection.isCollapsed) return;
  const range = selection.getRangeAt(0);
  const parent = range.commonAncestorContainer;
  const element = parent instanceof Element ? parent : parent.parentElement;
  const body = element?.closest(".markdown-body, [data-quote-body]");
  const row = body?.closest<HTMLElement>("[data-quote-id]");
  if (!body || !row || !container.contains(row) || element?.closest(omitted)) return;

  const text = visible(range, false);
  if (!text.trim()) return;
  const prefix = document.createRange();
  prefix.selectNodeContents(body);
  prefix.setEnd(range.startContainer, range.startOffset);
  // Explicit timeline selections use the full rendered prefix. The
  // picker presents a different view with earlier reference blocks omitted.
  const before = visible(prefix, false);
  const excerpt: Excerpt = {
    ...(body.querySelector("[data-reference-block]") && { includeReferenceBlocks: true }),
    text, selection: { anchor: before.length, focus: before.length + text.length },
    compactStart: before.replace(/\p{White_Space}/gu, "").length,
  };
  // Anchor actions to the visible selection, including in a long reply
  // whose normal footer is still below the viewport.
  const rect = range.getBoundingClientRect?.();
  const bounds = row.getBoundingClientRect();
  const viewport = container.getBoundingClientRect();
  const placement = rect && rect.height > 0 ? {
    top: (rect.top - viewport.top > 40 ? rect.top - 38 : Math.min(viewport.bottom - 38, rect.bottom + 4)) - bounds.top,
    left: Math.max(0, Math.min(bounds.width - 184, rect.left - bounds.left)),
  } : undefined;
  return { id: row.dataset.quoteId, excerpt, placement };
}

export function useMessageSelection(container: RefObject<HTMLElement | null>) {
  const [selected, setSelected] = useState<ReturnType<typeof readSelection>>();
  useEffect(() => {
    const node = container.current;
    if (!node) return;
    const change = () => setSelected(readSelection(node));
    document.addEventListener("selectionchange", change);
    node.addEventListener("mouseup", change);
    node.addEventListener("keyup", change);
    return () => {
      document.removeEventListener("selectionchange", change);
      node.removeEventListener("mouseup", change);
      node.removeEventListener("keyup", change);
    };
  }, [container]);
  return selected;
}
