import type { FileDiff } from "./ipc";

export function* diffLines(diff: string) {
  let before: number | null = null;
  let after: number | null = null;
  const content = diff.replace(/\r\n/g, "\n").replace(/\n$/, "");
  if (!content) return;
  for (const text of content.split("\n")) {
    const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(text);
    if (hunk) {
      before = Number(hunk[1]);
      after = Number(hunk[2]);
    }
    const addition = text.startsWith("+") && (after != null || !text.startsWith("+++"));
    const deletion = text.startsWith("-") && (before != null || !text.startsWith("---"));
    const context = text.startsWith(" ");
    yield {
      text,
      addition,
      deletion,
      hunk: Boolean(hunk),
      before: before !== null && (deletion || context) ? before++ : null,
      after: after !== null && (addition || context) ? after++ : null,
    };
  }
}

export function diffStats(files: FileDiff[] | FileDiff) {
  let added = 0;
  let removed = 0;
  for (const file of Array.isArray(files) ? files : [files]) {
    for (const line of diffLines(file.diff)) {
      if (line.addition) added++;
      if (line.deletion) removed++;
    }
  }
  return { added, removed };
}
