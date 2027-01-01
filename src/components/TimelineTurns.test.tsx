import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { SearchHit, TimelineItem, TurnBoundary } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { createMockIpc, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Timeline } from "./Timeline";

const visit = { threadId: "thread-1", saved: null };
const turn: TurnBoundary = {
  id: "t", status: "completed", startedAtMs: new Date(2024, 11, 30, 14, 29, 26).getTime(),
  completedAtMs: new Date(2024, 11, 30, 14, 32).getTime(), durationMs: 154000,
};
function row(id: string, kind: TimelineItem["kind"], phase?: string): TimelineItem {
  return { id, kind, phase, turnId: turn.id, createdAt: 0 };
}
const command = row("cmd", { type: "commandExecution", status: "completed", command: "make", cwd: "/tmp",
  output: "🪴E340\nother", durationMs: 1, exitCode: 0 });
const file = row("file", { type: "fileChange", status: "completed",
  files: [{ path: "main.rs", kind: "update", diff: "+fallback" }] });
const items = [
  row("user", { type: "userMessage", text: "Original task", attachments: [] }),
  row("comment", { type: "assistantMessage", text: "Progress" }, "commentary"),
  command, file,
  row("steer", { type: "userMessage", text: "Additional task", attachments: [] }),
  row("plan", { type: "plan", text: "Formal plan" }),
  row("final", { type: "assistantMessage", text: "All done" }, "final_answer"),
];

beforeEach(() => {
  useAppStore.getState().reset();
  useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  window.getSelection()?.removeAllRanges();
});

it("folds only completed work and leaves steering, plan, answer and lazy turn diff outside", () => {
  const snapshot = makeSnapshot({ items, turns: [{ ...turn, diff: "+aggregate", resolved: [
    { category: "command", outcome: "acceptedForSession" },
    { category: "userInput", outcome: "answered" },
  ] }] });
  const { rerender } = renderWithProviders(<Timeline snapshot={{ ...snapshot, activeTurnId: turn.id }} />);
  expect(screen.getByTestId("command-cmd")).toBeVisible();
  rerender(<Timeline snapshot={snapshot} />);
  for (const text of ["Original task", "Additional task", "Formal plan", "All done"]) {
    expect(screen.getByText(text)).toBeVisible();
  }
  const worked = screen.getByRole("button", { name: "Worked 2m 34s 12/30 14:32" });
  expect(worked).toHaveAttribute("aria-expanded", "false");
  expect(worked.title).toMatch(/2024\/12\/30 14:29:26.*\n.*2024\/12\/30 14:32:00/);
  expect(screen.queryByText("Progress")).toBeNull();
  expect(screen.queryByText("Command approval · Approved for this session")).toBeNull();
  expect(screen.queryByText("+aggregate")).toBeNull();
  const diff = screen.getByRole("button", { name: "Diff" });
  expect(screen.getByText("All done").compareDocumentPosition(diff) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(diff);
  expect(screen.getByText("+aggregate")).toBeVisible();
  expect(screen.queryByText("+fallback")).toBeNull();
  fireEvent.click(worked);
  expect(screen.getByText("Progress")).toBeVisible();
  expect(screen.getByText("Command approval · Approved for this session")).toBeVisible();
  expect(screen.getByText("Question · Answered")).toBeVisible();
  expect(screen.getByText("+aggregate")).toBeVisible();
});

it("shows repeated requests in resolution order without recreating pending cards", () => {
  const snapshot = makeSnapshot({ items: [items[0], items[6]], turns: [{ ...turn, resolved: [
    { category: "userInput", outcome: "answered" },
    { category: "userInput", outcome: "answered" },
    { category: "mcpForm", outcome: "declined" },
    { category: "mcpUrl", outcome: "resolved" },
  ] }] });
  renderWithProviders(<Timeline snapshot={snapshot} />);
  expect(screen.queryByRole("list", { name: "Resolved requests" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Worked/ }));
  const list = within(screen.getByRole("list", { name: "Resolved requests" }));
  expect(list.getAllByRole("listitem").map((item) => item.textContent)).toEqual([
    "Question · Answered", "Question · Answered", "MCP form · Declined", "MCP link request · Resolved",
  ]);
  expect(list.queryByRole("button")).toBeNull();
  expect(list.queryByRole("link")).toBeNull();
  expect(list.queryByRole("textbox")).toBeNull();
});

it("groups historical records by path without collapsing repeated edits into a synthetic patch", () => {
  const last = row("last", { type: "fileChange", status: "completed", files: [
    { path: "other.rs", kind: "add", diff: "+other" },
    { path: "main.rs", kind: "update", diff: "+after" },
  ] });
  const snapshot = makeSnapshot({ items: [file, last], turns: [turn] });
  renderWithProviders(<Timeline snapshot={snapshot} />);
  fireEvent.click(screen.getByRole("button", { name: "Diff" }));
  fireEvent.click(screen.getByRole("button", { name: /main.rs/ }));
  expect(screen.getByText("+fallback")).toBeVisible();
  expect(screen.getByText("+after")).toBeVisible();
  expect(screen.queryByText("+other")).toBeNull();
});

it("keeps an expanded Diff open when a trailing tool is revealed or folded", () => {
  const snapshot = makeSnapshot({ items: [command, file], turns: [turn] });
  renderWithProviders(<Timeline snapshot={snapshot} />);
  fireEvent.click(screen.getByRole("button", { name: "Diff" }));
  const worked = screen.getByRole("button", { name: /Worked/ });
  fireEvent.click(worked);
  expect(screen.getByText("+fallback")).toBeVisible();
  fireEvent.click(worked);
  expect(screen.getByText("+fallback")).toBeVisible();
});

it.each(["failed", "interrupted"])("keeps %s work visible and uses only applied files for historical diffs", (status) => {
  useAppStore.getState().setSettings({ ...sampleSettings, language: "zhCn" });
  const snapshot = makeSnapshot({ items, turns: [{ ...turn, status, resolved: [
    { category: "fileChange", outcome: "cancelled" },
  ] }] });
  const { rerender } = renderWithProviders(<Timeline snapshot={snapshot} />);
  expect(screen.getByTestId("command-cmd")).toBeVisible();
  expect(screen.queryByText(/Worked/)).toBeNull();
  expect(screen.getByText("文件变更审批 · 已取消")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Diff" }));
  expect(screen.getByText("+fallback")).toBeVisible();
  rerender(<Timeline snapshot={{ ...snapshot, turns: [{ ...turn, diff: "" }] }} />);
  expect(screen.queryByRole("button", { name: "Diff" })).toBeNull();
  rerender(<Timeline snapshot={{ ...snapshot, items: [command] }} />);
  expect(screen.queryByRole("button", { name: "Diff" })).toBeNull();
});

it("keeps legacy answers outside, omits unknown times and uses local time today", () => {
  const today = new Date();
  today.setHours(8, 7);
  const snapshot = makeSnapshot({
    items: [row("a", { type: "assistantMessage", text: "Looking" }), command,
      row("b", { type: "assistantMessage", text: "Legacy answer" })],
    turns: [{ ...turn, startedAtMs: null, completedAtMs: today.getTime(), durationMs: null }],
  });
  const { rerender } = renderWithProviders(<Timeline snapshot={snapshot} />);
  expect(screen.getByRole("button", { name: "Worked 08:07" })).toBeVisible();
  expect(screen.getByText("Legacy answer")).toBeVisible();
  expect(screen.queryByText("Looking")).toBeNull();
  rerender(<Timeline snapshot={{ ...snapshot, turns: [{ ...snapshot.turns[0], completedAtMs: null }] }} />);
  expect(screen.getByRole("button", { name: "Worked" })).not.toHaveAttribute("title");
});

it("opens only the matched work and output, quotes the selection and preserves an earlier toggle", async () => {
  useAppStore.getState().setFindOpen(true);
  const hit: SearchHit = { turnId: "t", itemId: "cmd", attachmentIndex: null, start: 2, end: 6, compactStart: 2,
    excerpt: { before: "🪴", text: "E340", after: "" } };
  const ipc = createMockIpc({ threadFind: vi.fn(async () => ({ total: 1, hits: [hit] })) });
  const onReference = vi.fn();
  const snapshot = makeSnapshot({
    items: [{ ...command, id: "a", turnId: "a" }, ...items, { ...command, id: "b", turnId: "b" }],
    turns: [{ ...turn, id: "a" }, turn, { ...turn, id: "b" }],
  });
  renderWithProviders(<Timeline visit={visit} snapshot={snapshot} onReference={onReference} />, { ipc });
  fireEvent.click(screen.getAllByRole("button", { name: /Worked/ })[0]);
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "E340" } });
  const target = await screen.findByTestId("timeline-item-cmd");
  expect(ipc.threadFind).toHaveBeenCalledWith(visit.threadId, "E340", 0, true);
  expect(target).toHaveAttribute("data-highlighted", "true");
  expect(screen.getByTestId("command-a")).toBeVisible();
  expect(screen.queryByTestId("command-b")).toBeNull();
  const mark = target.querySelector("mark")!;
  expect(mark).toHaveTextContent("E340");
  expect(ipc.threadHistory).not.toHaveBeenCalled();
  const range = document.createRange();
  range.selectNodeContents(mark);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(mark);
  fireEvent.click(within(target).getByRole("button", { name: "Quote selection" }));
  expect(onReference).toHaveBeenCalledWith(expect.objectContaining({
    author: "tool", text: "E340", selection: { anchor: 2, focus: 6 }, position: { turnId: "t", itemId: "cmd" },
  }));
});

it("expands a jumped-to progress update from paged history without opening the adjacent turn", async () => {
  useAppStore.setState({ destination: { kind: "session", threadId: visit.threadId, projectId: 1,
    jump: { turnId: "t", itemId: "comment" } } });
  const ipc = createMockIpc({ threadHistory: async () => ({ items, turns: [
    { ...turn, resolved: [{ category: "permissions" as const, outcome: "declined" as const }] },
  ] }) });
  const snapshot = makeSnapshot({ items: [{ ...command, turnId: "z", id: "z" }], turns: [{ ...turn, id: "z" }] });
  renderWithProviders(<Timeline visit={visit} snapshot={snapshot} />, { ipc });
  await waitFor(() => expect(screen.getByTestId("timeline-item-comment")).toHaveAttribute("data-highlighted", "true"));
  expect(screen.queryByTestId("command-z")).toBeNull();
  expect(screen.getByText("Permission request · Declined")).toBeVisible();
});

it("opens each subagent by its own ID, with available task, name, status and full summary", () => {
  const onOpenSubagent = vi.fn();
  const base = { type: "subAgentActivity" as const, childThreadId: "z", status: "completed",
    model: null, reasoningEffort: null };
  const snapshot = makeSnapshot({ items: [
    row("spawn", { ...base, tool: "spawnAgent", prompt: "Run tests",
      agents: [{ threadId: "z", status: "running", name: "Tester", message: null }] }),
    row("wait", { ...base, tool: "wait", prompt: null, agents: [
      { threadId: "a", status: "running", message: null }, { threadId: "z", status: "completed", message: "Tests passed" },
    ] }),
  ] });
  renderWithProviders(<Timeline snapshot={snapshot} onOpenSubagent={onOpenSubagent} />);
  const card = within(screen.getByTestId("subagent-wait"));
  fireEvent.click(card.getByRole("button", { name: /Subagent activity/ }));
  for (const label of ["Run tests", "Tester", "Tests passed", "running"]) expect(card.getByText(label)).toBeVisible();
  fireEvent.click(card.getByRole("button", { name: "Open subagent a" }));
  fireEvent.click(card.getByRole("button", { name: "Open subagent Tester" }));
  expect(onOpenSubagent.mock.calls).toEqual([["a"], ["z"]]);
});
