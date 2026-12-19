import { describe, expect, it } from "vitest";

import { diffLines, diffStats } from "./diff";

describe("unified diff display", () => {
  it("tracks both line numbers through additions, removals and hunk boundaries", () => {
    const diff = "@@ -8,2 +9,3 @@\r\n before\r\n-old\r\n+new\r\n+extra\r\n@@ -70 +90 @@\r\n after\r\n";
    expect(Array.from(diffLines(diff), ({ before, after }) => [before, after])).toEqual([
      [null, null], [8, 9], [9, null], [null, 10], [null, 11], [null, null], [70, 90],
    ]);
  });

  it("excludes file headers but counts changes beginning with plus or minus signs", () => {
    const files = [
      { path: "a", kind: "update", diff: "--- a/a\n+++ b/a\n@@ -1 +1 @@\n---old\n+++new" },
      { path: "b", kind: "add", diff: "+first\n+second" },
      { path: "c", kind: "update", diff: "" },
    ];
    expect(diffStats(files)).toEqual({ added: 3, removed: 1 });
    expect(diffStats(files[0])).toEqual({ added: 1, removed: 1 });
    expect(Array.from(diffLines(""))).toEqual([]);
  });
});
