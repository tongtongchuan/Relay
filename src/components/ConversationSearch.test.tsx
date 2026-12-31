import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useCoreEvents } from "../hooks/useCoreEvents";
import { useShortcuts } from "../hooks/useShortcuts";
import { useThreadActions } from "../hooks/useThreadActions";
import type { CoreEvent, RelayIpc, SearchGroup, SearchHit, SearchPage, TimelineItem } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { gate } from "../test/workspace";
import { Workspace } from "./Workspace";

function App() {
  useCoreEvents();
  useShortcuts(useThreadActions(), true);
  return <Workspace />;
}

const hit = (itemId: string, compactStart = 0, text = "会议"): SearchHit => ({
  turnId: "t", itemId, attachmentIndex: null, start: compactStart, end: compactStart + text.length,
  compactStart, excerpt: { before: "", text, after: "" },
});

const group: SearchGroup = {
  threadId: "thread-1", title: "Notes", titleMatch: null, projectId: 1,
  first: hit("a"), moreHits: true, archived: false,
};
const page = (overrides: Partial<SearchPage> = {}): SearchPage => ({
  groups: [group], pending: 0, failed: 0, paused: false, hasMore: false, ...overrides,
});
const item = (id: string, text: string): TimelineItem => ({
  id, turnId: "t", createdAt: 0, kind: { type: "assistantMessage", text },
});
const items = [
  item("a", "会**议**"),
  item("b", "| X | Y |\n| --- | --- |\n| 会议 | 会议 |"),
  item("c", "```ts\nconst a = 'Cafe\u0301';\n```"),
  { ...item("p", ""), kind: { type: "plan", text: "会议" } },
  { ...item("u", ""), kind: { type: "userMessage", text: "会议", attachments: [
    { id: "file", path: "/private/会议.md", name: "会议.md", mimeType: null },
  ] } },
] satisfies TimelineItem[];
const matches = [hit("a"), hit("b", 4), hit("c", 8, "Cafe\u0301"), hit("p"), { ...hit("u"), attachmentIndex: 0 }];

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

async function openFind(ipc: RelayIpc) {
  const { container } = renderWithProviders(<App />, { ipc });
  fireEvent.click(await screen.findByText("Fix the failing test"));
  await screen.findByTestId("timeline-item-a", {}, { timeout: 4000 });
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  const input = screen.getByRole("textbox", { name: "Find in conversation" });
  fireEvent.change(input, { target: { value: "会议" } });
  return container;
}

it("forks through a highlighted reply loaded from earlier history", async () => {
  const recent = { ...item("a", "Later reply"), turnId: "next" };
  const ipc = createMockIpc({
    threadOpen: async () => makeSnapshot({ items: [recent] }),
    threadHistory: async () => ({ items: [item("earlier", "会议"), recent], turns: [] }),
    threadFind: async () => ({ total: 1, hits: [hit("earlier")] }),
  });
  await openFind(ipc);
  const reply = await screen.findByTestId("timeline-item-earlier");
  await waitFor(() => expect(reply.querySelector("mark")).toHaveTextContent("会议"));
  fireEvent.click(within(reply).getByRole("button", { name: "Fork through this reply" }));
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Fork" }));
  await waitFor(() => expect(ipc.threadFork).toHaveBeenCalledExactlyOnceWith("thread-1", {
    position: { turnId: "t", itemId: "earlier" }, boundary: "throughReply",
  }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

it("loads shortened bodies once, preserving unrelated and subsequent live edits", async () => {
  const ipc = createMockIpc({
    threadOpen: async () => makeSnapshot({ items: [item("a", "short"), item("b", "…"), item("c", "live")] }),
    threadHistory: vi.fn(async () => ({ items: [item("a", "short 会议"), item("b", "会**议**"), item("c", "older text")], turns: [] })),
    threadFind: async () => ({ total: 2, hits: [hit("a", 5), hit("b")] }),
  });
  await openFind(ipc);
  await screen.findByText("1 / 2");
  const first = screen.getByTestId("timeline-item-a");
  await waitFor(() => expect(first.querySelector("mark")).toHaveTextContent("会议"));
  expect(screen.getByTestId("timeline-item-c")).toHaveTextContent("live");
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Find in conversation" }), { key: "Enter" });
  expect(screen.getByTestId("timeline-item-b").querySelectorAll("mark")).toHaveLength(2);
  act(() => useThreadStore.getState().applyEvent("thread-1", 2, {
    type: "timelineItemUpsert", item: item("a", "short 会议 updated"),
  }));
  expect(first).toHaveTextContent("short 会议 updated");
  expect(ipc.threadHistory).toHaveBeenCalledOnce();
});

it("keeps edits that arrived while a global jump was reading full history", async () => {
  const blocked = gate();
  const ipc = createMockIpc({
    threadOpen: async () => makeSnapshot({ items: [item("a", "short")] }),
    threadHistory: vi.fn(async () => {
      await blocked.wait;
      return { items: [item("prefix", "earlier"), item("a", "short 会议 old reply")], turns: [] };
    }),
    searchConversations: async () => page({ groups: [{ ...group, first: hit("a", 5) }] }),
  });
  renderWithProviders(<App />, { ipc });
  await waitFor(() => expect(useAppStore.getState().activeProjectId).toBe(1));
  fireEvent.keyDown(window, { key: "k", ctrlKey: true });
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.change(dialog.getByRole("textbox"), { target: { value: "会议" } });
  fireEvent.click(await dialog.findByText("Notes"));
  await waitFor(() => expect(ipc.threadHistory).toHaveBeenCalledOnce());
  act(() => useThreadStore.getState().applyEvent("thread-1", 2, {
    type: "timelineItemDelta", itemId: "a", delta: " 会议 new",
  }));
  await act(async () => blocked.release());
  await screen.findByTestId("timeline-item-prefix");
  const row = screen.getByTestId("timeline-item-a");
  expect(row).toHaveTextContent("short 会议 new");
  expect(row.querySelector("mark")).toHaveTextContent("会议");
});

it.each([["\uFEFF", 3], ["\u0085", 2]] as const)(
  "uses Rust's compact offset after %j without requesting full history", async (separator, offset) => {
    const ipc = createMockIpc({
      threadOpen: async () => makeSnapshot({ items: [item("a", "ab" + separator + "会议")] }),
      threadFind: async () => ({ total: 1, hits: [hit("a", offset)] }),
    });
    const container = await openFind(ipc);
    await screen.findByText("1 / 1");
    expect(container.querySelector("article mark")).toHaveTextContent("会议");
    expect(ipc.threadHistory).not.toHaveBeenCalled();
  },
);

it("batches streamed changes and follows a temporary Plan through replacement and removal", async () => {
  let emit!: (event: CoreEvent) => void;
  let hits: SearchHit[] = [];
  const reply = item("a", "short");
  const plan = (id: string): TimelineItem => ({ ...item(id, ""), kind: { type: "plan", text: "会议" } });
  const ipc = createMockIpc({
    subscribe: async (listener) => { emit = listener; return () => undefined; },
    threadOpen: async () => makeSnapshot({ items: [reply], status: "running", activeTurnId: "t" }),
    threadFind: vi.fn(async () => ({ total: hits.length, hits })),
    threadHistory: async () => ({ items: [item("a", "short 会议"), plan("plan-t")], turns: [] }),
  });
  const container = await openFind(ipc);
  await screen.findByText("No matches");
  let seq = 1;
  const send = (event: Extract<CoreEvent, { type: "thread" }>["event"]) =>
    emit({ type: "thread", threadId: "thread-1", seq: ++seq, event });
  hits = [hit("a", 5)];
  act(() => {
    send({ type: "timelineItemDelta", itemId: "a", delta: " 会" });
    send({ type: "timelineItemDelta", itemId: "a", delta: "议" });
  });
  await screen.findByText("1 / 1");
  expect(container.querySelector("article mark")).toHaveTextContent("会议");
  expect(ipc.threadFind).toHaveBeenCalledTimes(2);
  hits = [hit("a", 5), hit("plan-t")];
  act(() => send({ type: "timelineItemUpsert", item: plan("plan-t") }));
  await screen.findByText("1 / 2");
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Find in conversation" }), { key: "Enter" });
  expect(screen.getByTestId("plan-plan-t").querySelector("mark")).toHaveTextContent("会议");
  hits = [hit("a", 5), hit("final")];
  act(() => {
    send({ type: "timelineItemRemove", itemId: "plan-t" });
    send({ type: "timelineItemUpsert", item: plan("final") });
  });
  await waitFor(() => expect(screen.getByTestId("plan-final").querySelector("mark")).toHaveTextContent("会议"));
  expect(screen.queryByTestId("plan-plan-t")).toBeNull();
  hits = [hit("a", 5)];
  act(() => send({ type: "timelineItemRemove", itemId: "final" }));
  await screen.findByText("1 / 1");
  expect(screen.queryByTestId("plan-final")).toBeNull();
  expect(screen.queryByTestId("plan-plan-t")).toBeNull();
});

it("debounces literal search, isolates stale responses and exposes index controls without a false empty state", async () => {
  const blocked = gate();
  const search = vi.fn<RelayIpc["searchConversations"]>(async (request) => {
    if (request.query === "late") {
      await blocked.wait;
      return page({ groups: [{ ...group, title: "Stale" }] });
    }
    return request.query ? page({ pending: 1, failed: 2, groups: [] }) : page({ groups: [] });
  });
  const { ipc } = renderWithProviders(<App />, { ipc: createMockIpc({ searchConversations: search }) });
  fireEvent.keyDown(window, { key: "k", ctrlKey: true, isComposing: true });
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "Search conversations" }));
  const dialog = within(screen.getByRole("dialog"));
  const input = dialog.getByRole("textbox");
  await waitFor(() => expect(input).toHaveFocus());
  expect(search).toHaveBeenCalledWith(expect.objectContaining({ query: "", includeArchived: false }));
  fireEvent.change(input, { target: { value: "late" } });
  await waitFor(() => expect(search).toHaveBeenCalledWith(expect.objectContaining({ query: "late" })));
  fireEvent.change(input, { target: { value: "会议-_" } });
  fireEvent.click(dialog.getByText("Include archived"));
  fireEvent.click(dialog.getByRole("button", { name: "Messages" }));
  fireEvent.change(dialog.getByRole("combobox"), { target: { value: "1" } });
  await dialog.findByText(/Indexing 1/);
  expect(search).toHaveBeenLastCalledWith({ query: "会议-_", offset: 0, category: "messages",
    includeArchived: true, scope: { kind: "project", projectId: 1 } });
  await act(async () => blocked.release());
  expect(dialog.queryByText("Stale")).toBeNull();
  expect(dialog.queryByText("No matches")).toBeNull();
  fireEvent.click(dialog.getByText("Retry"));
  await waitFor(() => expect(ipc.searchIndex).toHaveBeenCalledWith("retry"));
  fireEvent.keyDown(input, { key: "Escape", isComposing: true });
  expect(screen.getByRole("dialog")).toBeVisible();
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("previews grouped hits without opening, then jumps to an archived table cell and returns to the draft", async () => {
  const session = makeSession({ archivedAt: 123 });
  const ipc = createMockIpc({
    sessionsList: async (scope) => scope.kind === "project" ? [makeSessionSummary({ session })] : [],
    sessionsGet: vi.fn(async () => session),
    threadReadArchived: vi.fn(async () => ({ items, turns: [] })),
    searchConversations: async () => page({ groups: [{ ...group, archived: true }] }),
    threadFind: vi.fn(async () => ({ total: 2, hits: matches.slice(0, 2) })),
  });
  renderWithProviders(<App />, { ipc });
  await waitFor(() => expect(useAppStore.getState().activeProjectId).toBe(1));
  fireEvent.keyDown(window, { key: "k", metaKey: true });
  const dialog = within(screen.getByRole("dialog"));
  fireEvent.click(dialog.getByText("Include archived"));
  fireEvent.change(dialog.getByRole("textbox"), { target: { value: "会议" } });
  fireEvent.click(await dialog.findByRole("button", { name: "Matches" }));
  await waitFor(() => expect(dialog.getAllByText("会议")).toHaveLength(2));
  expect(ipc.threadFind).toHaveBeenCalledWith("thread-1", "会议", 0, false);
  expect(ipc.sessionsGet).not.toHaveBeenCalled();
  expect(ipc.threadOpen).not.toHaveBeenCalled();
  expect(ipc.readingSave).not.toHaveBeenCalled();
  fireEvent.click(dialog.getAllByText("会议")[1]);
  const row = await screen.findByTestId("timeline-item-b", {}, { timeout: 4000 });
  expect(row.querySelector("td:last-child mark")).toHaveTextContent("会议");
  expect(useAppStore.getState().destination?.kind).toBe("archived");
  expect(ipc.threadOpen).not.toHaveBeenCalled();
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  const input = screen.getByRole("textbox", { name: "Find in conversation" });
  fireEvent.change(input, { target: { value: "会议" } });
  await screen.findByText("1 / 2");
  expect(ipc.threadOpen).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { key: "Escape" });
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(useAppStore.getState().destination?.kind).toBe("newProject");
});

it("finds across Markdown, code, collapsed plans and chips, fetching the missing prefix only once", async () => {
  const ipc = createMockIpc({
    threadOpen: async () => makeSnapshot({ items: items.slice(1) }),
    threadHistory: vi.fn(async () => ({ items, turns: [] })),
    threadFind: vi.fn(async () => ({ total: matches.length, hits: matches })),
  });
  const { container } = renderWithProviders(<App />, { ipc });
  fireEvent.click(await screen.findByText("Fix the failing test"));
  const plan = await screen.findByTestId("plan-p", {}, { timeout: 4000 });
  fireEvent.click(within(plan).getByRole("button"));
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  const input = screen.getByRole("textbox", { name: "Find in conversation" });
  fireEvent.change(input, { target: { value: "会议" } });
  await screen.findByText("1 / 5");
  const first = await screen.findByTestId("timeline-item-a");
  expect([...first.querySelectorAll("mark")].map((part) => part.textContent).join("")).toBe("会议");
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  expect(screen.getByText("1 / 5")).toBeVisible();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(container.querySelector("td:last-child mark")).toHaveTextContent("会议");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(container.querySelector("pre code mark")).toHaveTextContent("Cafe\u0301");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(plan.querySelector("mark")).toHaveTextContent("会议");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(container.querySelector('[title="/private/会议.md"] mark')).toHaveTextContent("会议");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(screen.getByText("1 / 5")).toBeVisible();
  fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
  expect(screen.getByText("5 / 5")).toBeVisible();
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.queryByRole("search")).toBeNull();
  expect(container.querySelector("mark")).toBeNull();
  expect(ipc.threadHistory).toHaveBeenCalledTimes(1);
  expect(ipc.threadFind).toHaveBeenCalledTimes(1);
});

it("opens a keyboard-selected occurrence above the fold, keeps its position through output and restores Back", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(300);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(1000);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const node = this.closest("#thread-timeline");
    const index = Number(this.closest("article")?.dataset.timelineIndex ?? 0);
    const top = index * 100 + (this.tagName === "MARK" ? 50 : 0) - (node && node !== this ? node.scrollTop : 0);
    return new DOMRect(0, top, 500, 100);
  });
  const live = Array.from({ length: 10 }, (_, index) => item(String(index), "会议 / 会议"));
  const ipc = createMockIpc({
    threadOpen: async () => makeSnapshot({ items: live }),
    searchConversations: async () => page({ groups: [{ ...group, first: hit("4", 3), moreHits: false }] }),
  });
  renderWithProviders(<App />, { ipc });
  fireEvent.click(await screen.findByText("Fix the failing test"));
  const scroll = await screen.findByTestId("timeline-scroller", {}, { timeout: 4000 });
  scroll.scrollTop = 124;
  fireEvent.scroll(scroll);
  fireEvent.keyDown(window, { key: "k", ctrlKey: true });
  const dialog = within(screen.getByRole("dialog"));
  const input = dialog.getByRole("textbox");
  fireEvent.change(input, { target: { value: "会议" } });
  await dialog.findByText("Notes");
  fireEvent.keyDown(input, { key: "ArrowDown" });
  const choice = dialog.getByRole("button", { name: /Notes/ });
  expect(choice).toHaveFocus();
  fireEvent.keyDown(choice, { key: "Enter" });
  await waitFor(() => expect(scroll.scrollTop).toBe(360));
  expect(screen.getByTestId("timeline-item-4").querySelector("mark")?.previousSibling?.textContent).toBe("会议 / ");
  act(() => useThreadStore.getState().upsertSnapshot(makeSnapshot({ seq: 2, items: [...live, item("11", "new")] })));
  expect(scroll.scrollTop).toBe(360);
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(scroll.scrollTop).toBe(124);
  fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
  expect(scroll.scrollTop).toBe(360);
  fireEvent.keyDown(window, { key: "f", ctrlKey: true });
  const find = screen.getByRole("textbox", { name: "Find in conversation" });
  fireEvent.keyDown(find, { key: "Escape" });
  expect(scroll.scrollTop).toBe(360);
});
