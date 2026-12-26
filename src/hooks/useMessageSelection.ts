import { useEffect, useState, type RefObject } from "react";
import type { ReferenceSnapshot } from "../lib/ipc";

type Excerpt = Pick<ReferenceSnapshot, "text" | "selection" | "compactStart">;
const omitted = "[data-quote-ignore], [data-footnote-backref], .footnotes h2, button";

function visible(range: Range, omitReferences: boolean) {
  const fragment = range.cloneContents();
  fragment.querySelectorAll(omitted).forEach((node) => node.remove());
  if (omitReferences) fragment.querySelectorAll("[data-reference-block]").forEach((node) => node.remove());
  // GFM tables and task state otherwise disappear in textContent. Range
  // cloning keeps partially selected cells, even without their parent row.
  for (const input of fragment.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')) {
    input.replaceWith(input.checked ? "[x]" : "[ ]");
  }
  for (const cell of fragment.querySelectorAll("th, td")) {
    if (cell.previousElementSibling) cell.prepend("\t");
  }
  for (const block of fragment.querySelectorAll("tr, li, p, tbody")) {
    if (block.previousElementSibling) block.prepend("\n");
  }
  for (const br of fragment.querySelectorAll("br")) br.replaceWith("\n");
  return fragment.textContent ?? "";
}

// Whole-message quotations use rendered prose. Copy still uses original Markdown.
export function messageText(row: Element) {
  const body = row.querySelector(".markdown-body");
  if (!body) return "";
  const range = document.createRange();
  range.selectNodeContents(body);
  return visible(range, true).trim();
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
  const before = visible(prefix, true);
  const excerpt: Excerpt = {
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
