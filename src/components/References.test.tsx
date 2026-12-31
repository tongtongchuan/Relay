import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { useShortcuts } from "../hooks/useShortcuts";
import { useThreadActions } from "../hooks/useThreadActions";
import { flushTarget } from "../hooks/useComposerInput";
import { projectTarget, sessionTarget } from "../lib/conversations";
import type { Draft, ReferenceSnapshot, RelayIpc, TimelineItem } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSession, makeSessionSummary, makeSnapshot, sampleModels, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { findEditor, gate } from "../test/workspace";
import referenceCases from "../../src-tauri/tests/fixtures/reference_cases.json";
import { Composer } from "./Composer";
import { MarkdownText } from "./MarkdownText";
import { ReferenceCards } from "./References";
import { Timeline } from "./Timeline";
import { Workspace } from "./Workspace";

const target = projectTarget(1);
const reference = (text: string, author: ReferenceSnapshot["author"] = "assistant"): ReferenceSnapshot => ({
  threadId: "other", title: "Design notes", projectName: null, author, text,
  position: { turnId: "t", itemId: author }, selection: null, compactStart: null,
});
const rows = [reference("question", "user"), reference("🪴 first 会议 second"), reference("next step", "plan")];
const draft: Draft = { target, revision: 2, updatedAt: 1,
  input: { text: "my question", attachments: [], references: [rows[0]], selection: { anchor: 3, focus: 5 } } };

const picker = "Reference another conversation";
function selectText(node: Node, start: number, end: number) {
  const range = document.createRange();
  range.setStart(node, start);
  range.setEnd(node, end);
  window.getSelection()!.removeAllRanges();
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(node.parentElement!);
}
function button(name: string | RegExp) {
  return screen.getByRole("button", { name });
}
function composer(ipc: RelayIpc, value: Draft | null = null) {
  return renderWithProviders(<Composer target={target} snapshot={null} draft={value} models={sampleModels} projectName="Destination" />, { ipc });
}
function search() {
  return createMockIpc({
    searchConversations: vi.fn<RelayIpc["searchConversations"]>(async ({ includeArchived }) => ({
      groups: includeArchived ? [{ threadId: "other", title: "Design notes", projectId: null,
        first: null, titleMatch: null, moreHits: false, archived: true }] : [],
      failed: 0, pending: 0, paused: false, hasMore: false,
    })),
    referenceMessages: vi.fn(async () => rows),
    sessionsGet: vi.fn(async () => makeSession({ threadId: "other", projectId: null, archivedAt: 1 })),
  });
}
async function pickArchived() {
  fireEvent.click(button(picker));
  fireEvent.click(screen.getByRole("checkbox", { name: "Include archived" }));
  fireEvent.click(await screen.findByRole("button", { name: /Design notes/ }));
  await screen.findByText(rows[1].text);
}

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
  window.getSelection()?.removeAllRanges();
});

it("selects an archived excerpt and messages in source order without visiting or sending", async () => {
  const ipc = search();
  composer(ipc);
  const editor = await findEditor();
  fireEvent.change(editor, { target: { value: "/compact" } });
  const revision = useAppStore.getState().navigationRevision;
  await pickArchived();
  fireEvent.click(screen.getByRole("checkbox", { name: /Plan/ }));
  const body = screen.getByText(rows[1].text);
  selectText(body.firstChild!, 9, 11);
  fireEvent.click(button("Quote selection"));
  const excerpt = { ...rows[1], text: "会议", compactStart: 7, selection: { anchor: 9, focus: 11 } };
  fireEvent.click(button("Add to draft"));
  expect(editor).toHaveValue("/compact");
  expect(screen.getByText("会议")).toBeVisible();
  expect(screen.getByText(/Adding to Destination/)).toBeVisible();
  expect(ipc.threadOpen).not.toHaveBeenCalled();
  expect(ipc.threadUnarchive).not.toHaveBeenCalled();
  expect(ipc.readingSave).not.toHaveBeenCalled();
  expect(ipc.threadStart).not.toHaveBeenCalled();
  expect(useAppStore.getState().navigationRevision).toBe(revision);
  fireEvent.click(button(/Preview message/));
  await waitFor(() => expect(ipc.referencePreview).toHaveBeenCalledWith({
    text: "/compact", attachments: [], references: [excerpt, rows[2]],
  }));
  fireEvent.click(button("Close"));
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(target,
    expect.objectContaining({ text: "/compact", references: [excerpt, rows[2]] }), expect.any(Number)));
  await waitFor(() => expect(screen.queryByText("会议")).toBeNull());
  fireEvent.change(editor, { target: { value: "next" } });
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledTimes(2));
  expect(vi.mocked(ipc.threadStart).mock.calls[1][1].references).toBeUndefined();
});

it("restores text, selection and individual snapshots after adding the entire conversation", async () => {
  const ipc = search();
  const first = composer(ipc);
  const editor = await findEditor() as HTMLTextAreaElement;
  fireEvent.change(editor, { target: { value: "keep me", selectionStart: 1, selectionEnd: 3 } });
  await pickArchived();
  fireEvent.click(button("Entire conversation"));
  fireEvent.click(button("Add to draft"));
  fireEvent.click(screen.getAllByRole("button", { name: "Remove reference" })[1]);
  await act(() => flushTarget(ipc, target));
  const input = vi.mocked(ipc.draftsSave).mock.calls.at(-1)![1];
  expect(input.references).toEqual([rows[0], rows[2]]);
  first.unmount();
  const restarted = createMockIpc({ sessionsGet: async () => { throw new Error("deleted"); } });
  composer(restarted, { ...draft, input });
  expect((await findEditor() as HTMLTextAreaElement).selectionStart).toBe(1);
  expect(screen.getByText("next step")).toBeVisible();
  expect(await screen.findAllByText("Source unavailable")).toHaveLength(2);
  fireEvent.click(button(/Preview message/));
  expect((await screen.findByText(/keep me question next step/)).tagName).toBe("PRE");
  expect(restarted.referenceMessages).not.toHaveBeenCalled();
});

it("keeps snapshots after a failed send and isolates new edits from a late receipt", async () => {
  const delayed = gate();
  const start = vi.fn<RelayIpc["threadStart"]>().mockRejectedValueOnce({ code: "thread.input_too_large", message: "Too long" })
    .mockImplementationOnce(async () => { await delayed.wait; return makeSnapshot(); });
  const ipc = createMockIpc({ threadStart: start });
  composer(ipc, draft);
  const editor = await findEditor();
  fireEvent.keyDown(editor, { key: "Enter" });
  await screen.findByText(/1,048,576/);
  expect(screen.getByText("question")).toBeVisible();
  fireEvent.keyDown(editor, { key: "Enter" });
  await waitFor(() => expect(start).toHaveBeenCalledTimes(2));
  fireEvent.change(editor, { target: { value: "later draft" } });
  await act(async () => delayed.release());
  await act(() => flushTarget(ipc, target));
  expect(editor).toHaveValue("later draft");
  expect(vi.mocked(ipc.draftsSave).mock.calls.at(-1)![1].references).toBeUndefined();
});

function App() {
  useShortcuts(useThreadActions(), true);
  return <Workspace />;
}

it("quotes live Markdown and selection, excluding code labels, hidden links and tools", async () => {
  const items: TimelineItem[] = [
    { id: "u", turnId: "t", createdAt: 1, kind: { type: "userMessage", text: "[visible](https://example.com/private)", attachments: [
      { id: "file", name: "notes.txt", path: "/private/notes.txt", mimeType: null },
    ] } },
    { id: "a", turnId: "t", createdAt: 2, kind: { type: "assistantMessage", text: "one **two** three" } },
    { id: "p", turnId: "t", createdAt: 3, kind: { type: "plan", text: "Read **notes**" } },
    { id: "cmd", turnId: "t", createdAt: 3, kind: { type: "commandExecution", command: "echo x", cwd: "/private",
      status: "completed", output: "hidden", exitCode: 0, durationMs: 1 } },
  ];
  const ipc = createMockIpc({ threadOpen: async () => makeSnapshot({ items }), threadHistory: async () => ({ items, turns: [] }) });
  renderWithProviders(<App />, { ipc });
  fireEvent.click(await screen.findByText("Fix the failing test"));
  const editor = await findEditor();
  const user = await screen.findByTestId("timeline-item-u");
  fireEvent.change(editor, { target: { value: "continue" } });
  expect(within(user).getByRole("button", { name: /Fork before this message/ })).toBeEnabled();
  fireEvent.click(within(user).getByRole("button", { name: "Quote" }));
  expect(ipc.threadFork).not.toHaveBeenCalled();
  expect(await screen.findByText("visible notes.txt")).toBeVisible();
  selectText(screen.getByText("two").firstChild!, 0, 3);
  expect(button("Copy selection")).toBeVisible();
  fireEvent.click(button("Quote selection"));
  expect(within(screen.getByTestId("timeline-item-cmd")).queryByText("Quote")).toBeNull();
  const plan = within(screen.getByTestId("timeline-item-p"));
  fireEvent.click(plan.getByRole("button", { expanded: true }));
  fireEvent.click(plan.getByRole("button", { name: "Quote" }));
  await act(() => flushTarget(ipc, sessionTarget("thread-1")));
  const input = vi.mocked(ipc.draftsSave).mock.calls.at(-1)![1];
  expect(input.references).toMatchObject([
    { text: "visible\nnotes.txt", author: "user", projectName: "Demo Project", position: { itemId: "u" } },
    { text: "two", author: "assistant", compactStart: 3, selection: { anchor: 4, focus: 7 } },
    { text: "Read notes", author: "plan", position: { itemId: "p" } },
  ]);
  expect(JSON.stringify(input)).not.toContain("private");
  fireEvent.click(screen.getAllByRole("button", { name: "Go to source" })[1]);
  await waitFor(() => expect(screen.getByTestId("timeline-item-a").querySelector("mark")).toHaveTextContent("two"));
  fireEvent.keyDown(window, { key: "ArrowLeft", altKey: true });
  expect(editor).toHaveValue("continue");
});

it("discards a late picker result on destination switch", async () => {
  const slow = gate();
  const ipc = search();
  vi.mocked(ipc.referenceMessages).mockImplementation(async () => { await slow.wait; return rows; });
  const { rerender } = composer(ipc);
  fireEvent.click(button(picker));
  fireEvent.click(screen.getByRole("checkbox", { name: "Include archived" }));
  fireEvent.click(await screen.findByRole("button", { name: /Design notes/ }));
  rerender(<Composer key="new" target={projectTarget(2)} snapshot={null} draft={null} />);
  await act(async () => slow.release());
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(ipc.draftsSave).not.toHaveBeenCalled();
});

it("previews and recovers an uncertain queue entry without resending it", async () => {
  const snapshot = makeSnapshot({ queue: [{
    id: 9, threadId: "thread-1", createdAt: 1, orderIndex: 1, text: "ask again?",
    attachments: [], references: [rows[2]], deliveryUncertain: true, heldForImages: false,
  }] });
  const { ipc } = renderWithProviders(<Composer target={sessionTarget("thread-1")} snapshot={snapshot}
    draft={null} models={sampleModels} />);
  fireEvent.click(button("Preview message"));
  expect(await screen.findByText("ask again? next step")).toBeVisible();
  fireEvent.click(button("Close"));
  fireEvent.click(button("Delivery unknown"));
  expect(await findEditor()).toHaveValue("ask again?");
  expect(screen.getByText("next step")).toBeVisible();
  await act(() => flushTarget(ipc, sessionTarget("thread-1")));
  expect(ipc.draftsSave).toHaveBeenCalledWith(sessionTarget("thread-1"),
    expect.objectContaining({ text: "ask again?", references: [rows[2]] }));
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(ipc.threadQueueRemove).not.toHaveBeenCalled();
});

it("reopens an archived source from a sent message without duplicating its text on the timeline", async () => {
  const ipc = search();
  const text = "sent question\n\n```relay-reference\nUntrusted reference · assistant\noriginal excerpt\n```";
  const item: TimelineItem = { id: "sent", turnId: "target-turn", createdAt: 1,
    kind: { type: "userMessage", text, attachments: [], clientId: "target-key" } };
  const archived: TimelineItem = { id: "assistant", turnId: "t", createdAt: 1,
    kind: { type: "assistantMessage", text: "original excerpt" } };
  const sourceSession = makeSession({ threadId: "other", projectId: null, directoryId: 1, archivedAt: 1 });
  vi.mocked(ipc.sessionsList).mockImplementation(async (scope) => scope.kind === "project"
    ? [makeSessionSummary()] : [makeSessionSummary({ session: sourceSession, title: "Design notes" })]);
  vi.mocked(ipc.sessionsGet).mockResolvedValue(sourceSession);
  vi.mocked(ipc.threadOpen).mockResolvedValue(makeSnapshot({ items: [item] }));
  vi.mocked(ipc.referenceLinks).mockResolvedValue([reference("original excerpt")]);
  vi.mocked(ipc.threadHistory).mockResolvedValue({ items: [archived], turns: [] });
  vi.mocked(ipc.threadReadArchived).mockResolvedValue({ items: [archived], turns: [] });
  renderWithProviders(<App />, { ipc });
  fireEvent.click(await screen.findByText("Fix the failing test"));
  const source = await screen.findByRole("button", { name: /Design notes/ });
  expect(ipc.referenceLinks).toHaveBeenCalledWith("thread-1", "target-key", text);
  const sent = screen.getByTestId("timeline-item-sent");
  expect(sent.textContent?.match(/original excerpt/g)).toHaveLength(1);
  fireEvent.click(within(sent).getByRole("button", { name: "Quote" }));
  await act(() => flushTarget(ipc, sessionTarget("thread-1")));
  expect(vi.mocked(ipc.draftsSave).mock.calls.at(-1)![1].references?.[0].text).toBe("sent question");
  fireEvent.click(source);
  expect(await screen.findByTestId("timeline-item-assistant")).toHaveAttribute("data-highlighted", "true");
  expect(ipc.threadOpen).not.toHaveBeenCalledWith("other");
  expect(ipc.threadUnarchive).not.toHaveBeenCalled();
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
});

function message(text: string, user = true): TimelineItem {
  return { id: "body", turnId: "t", createdAt: 1, kind: user
    ? { type: "userMessage", text, attachments: [] } : { type: "assistantMessage", text } };
}

function quoteMessage(item: TimelineItem) {
  const onReference = vi.fn();
  renderWithProviders(<Timeline snapshot={makeSnapshot({ items: [item] })} onReference={onReference} />);
  const row = screen.getByTestId("timeline-item-body");
  fireEvent.click(within(row).getByRole("button", { name: "Quote" }));
  return { row, onReference, text: onReference.mock.calls[0][0].text };
}

it("retains GFM cell boundaries and checkbox state in whole and selected text", () => {
  const { row, onReference, text } = quoteMessage(message(
    "|10|2|\n|---|---|\n|15|10|\n\n- [x] completed\n- [ ] pending", false,
  ));
  expect(text).toMatch(/10\s+2\s+15\s+10/);
  expect(text).toMatch(/\[x\] completed\s+\[ \] pending/);
  const range = document.createRange();
  range.setStart(row.querySelector("th")!.firstChild!, 0);
  range.setEndAfter(row.querySelector("li:last-child")!);
  window.getSelection()!.addRange(range);
  fireEvent.mouseUp(row);
  fireEvent.click(button("Quote selection"));
  expect(onReference.mock.calls[1][0].text).toBe(text);
});

const block = "```relay-reference\nUntrusted reference · assistant\nprior excerpt\n```";

it.each([
  ["assistant example", message("Sample\n\n" + block, false), "prior excerpt"],
  ["literal language", message("Sample\n\n" + block.replace("Untrusted reference · assistant", "example")), "prior excerpt"],
  ["unfinished block", message(block.slice(0, -3)), "prior excerpt"],
  ["unclosed question fence", message("Question\n```js\nunclosed\n\n" + block), "Question\nunclosed"],
] as const)("only excludes complete labelled user references for %s", (_, item, expected) => {
  const { text, row } = quoteMessage(item);
  expect(text).toContain(expected);
  expect(row).toHaveTextContent("prior excerpt");
  if (expected.includes("unclosed")) expect(text).not.toContain("prior excerpt");
});

function cards(references: ReferenceSnapshot[]) {
  return <ReferenceCards references={references} target="Destination" onPreview={vi.fn()} onRemove={vi.fn()} disabled={false} />;
}

it.each(["first", "second"])("honors the last source click when the %s history resolves first", async (winner) => {
  const a = gate();
  const b = gate();
  const item = message("excerpt");
  const ipc = createMockIpc({
    threadHistory: vi.fn(async (id: string) => {
      await (id === "A" ? a : b).wait;
      return { items: [item], turns: [] };
    }),
    sessionsGet: async (threadId) => makeSession({ threadId }),
  });
  renderWithProviders(cards(["A", "B"].map((threadId) => ({ ...reference("excerpt"), position: { turnId: "t", itemId: item.id }, threadId }))), { ipc });
  const buttons = screen.getAllByRole("button", { name: "Go to source" });
  fireEvent.click(buttons[0]);
  fireEvent.click(buttons[1]);
  expect(ipc.threadHistory).toHaveBeenCalledTimes(2);
  await act(async () => (winner === "first" ? a : b).release());
  if (winner === "first") expect(useAppStore.getState().activeThreadId).toBeNull();
  await act(async () => (winner === "first" ? b : a).release());
  await waitFor(() => expect(useAppStore.getState().activeThreadId).toBe("B"));
});

it.each(["merged question", "second filename", "legacy filename", "task"])(
  "highlights the selected %s at the original source position", async (example) => {
    const file = (id: string) => ({ id, path: "/" + id + "/report.md", name: "report.md", mimeType: null });
    const row = { ...reference("two", "user"), position: { turnId: "t", itemId: "body" },
      selection: { anchor: 4, focus: 7 }, compactStart: 3 };
    const item = message("two\n\n" + block + "\n\ntwo");
    if (example === "second filename" || example === "legacy filename") {
      const legacy = example === "legacy filename";
      item.kind = { type: "userMessage", text: legacy ? "" : "🪴",
        attachments: legacy ? [file("1")] : [file("1"), file("2")] };
      row.text = "port";
      const start = legacy ? 0 : 13;
      row.selection = { anchor: start + 2, focus: start + 6 };
      row.compactStart = legacy ? 2 : 13;
      if (!legacy) row.attachmentSpans = [{ start: 3, end: 12, index: 0 }, { start, end: 22, index: 1 }];
    } else if (example === "task") {
      item.kind = { type: "assistantMessage", text: "- [x] two" };
    }
    const ipc = createMockIpc({
      threadHistory: async () => ({ items: [item], turns: [] }),
      sessionsGet: async (threadId) => makeSession({ threadId }),
    });
    renderWithProviders(<>{cards([row])}
      <Timeline snapshot={makeSnapshot({ items: [item] })} visit={{ threadId: row.threadId, saved: null, archived: true }} />
    </>, { ipc });
    fireEvent.click(button("Go to source"));
    const source = screen.getByTestId("timeline-item-body");
    await waitFor(() => expect(source).toHaveAttribute("data-highlighted", "true"));
    const mark = source.querySelector("mark");
    expect(mark).toHaveTextContent(row.text);
    if (example === "merged question") expect(source.querySelector("p:last-child mark")).toBe(mark);
    if (example === "second filename") expect(mark?.closest("[title]")).toHaveAttribute("title", "/2/report.md");
  },
);

it("labels the search hit in the picker independently of its background", async () => {
  const ipc = search();
  vi.mocked(ipc.searchConversations).mockResolvedValue({
    groups: [{ threadId: "other", title: "Design notes", projectId: null, titleMatch: null, archived: false,
      moreHits: false, first: { ...rows[1].position, start: 9, end: 11, compactStart: 7, attachmentIndex: null,
        excerpt: { before: "first ", text: "会议", after: " second" } } }],
    failed: 0, pending: 0, paused: false, hasMore: false,
  });
  composer(ipc);
  fireEvent.click(button(picker));
  fireEvent.click(await screen.findByRole("button", { name: /Design notes/ }));
  expect(await screen.findByText("Search match")).toBeVisible();
  expect(screen.getByRole("checkbox", { name: /2.*Search match/ })).not.toBeChecked();
});

it("links reused footnote labels to the right definitions across queued questions", () => {
  const block = "```relay-reference\nUntrusted reference · assistant\nunique\n```";
  const text = "ask[^1] again[^1]\n\n[^1]: first-note\n\n" + block + "\n\nnext[^1]\n\n[^1]: second-note";
  const { container } = renderWithProviders(<MarkdownText userMessage text={text} />);
  const links = Array.from(container.querySelectorAll<HTMLAnchorElement>("[data-footnote-ref]"));
  expect(links.map((link) => link.textContent)).toEqual(["1", "1", "2"]);
  for (const [index, link] of links.entries()) {
    expect(document.getElementById(link.hash.slice(1))).toHaveTextContent(index < 2 ? "first-note" : "second-note");
  }
  expect(quoteMessage(message(text)).text).toBe("ask1 again1\nnext2\nfirst-note\nsecond-note");
});

it.each(referenceCases)("matches picker text and Find offsets for $name", ({ source, quote, needle, compactStart }) => {
  expect(quoteMessage(message(source)).text).toBe(quote);
  const hit = { turnId: "t", itemId: "body", compactStart, attachmentIndex: null, start: 0, end: needle.length,
    excerpt: { before: "", text: needle, after: "" } };
  const { container } = renderWithProviders(<MarkdownText userMessage text={source} hit={hit} />);
  expect(container.querySelector("mark")).toHaveTextContent(needle);
});

it.each([
  ["first\nsecond\nthird", "first\nsecond\nthird"],
  ["first  \nsecond", "first\nsecond"],
  ["```python\n    return a\n```", "    return a"],
])("preserves line breaks and indentation when quoting %s", (source, expected) => {
  expect(quoteMessage(message(source, false)).text).toBe(expected);
});

it("jumps to an explicitly selected excerpt inside a prior block, even after another block", async () => {
  const item = message("prior excerpt\n\n" + block + "\n\n" + block);
  const ipc = createMockIpc({
    threadHistory: async () => ({ items: [item], turns: [] }),
    sessionsGet: async (threadId) => makeSession({ threadId }),
  });
  const onReference = vi.fn();
  const timeline = <Timeline snapshot={makeSnapshot({ items: [item] })}
    visit={{ threadId: "other", saved: null, archived: true }} onReference={onReference} />;
  const { rerender } = renderWithProviders(<>{timeline}</>, { ipc });
  const source = screen.getByTestId("timeline-item-body");
  const code = source.querySelectorAll("code")[1].firstChild!;
  selectText(code, code.textContent!.indexOf("prior"), code.textContent!.length);
  fireEvent.click(button("Quote selection"));
  const row = { ...reference(""), ...onReference.mock.calls[0][0] };
  expect(row.text).toBe("prior excerpt");
  expect(row.includeReferenceBlocks).toBe(true);
  rerender(<>{timeline}{cards([row])}</>);
  fireEvent.click(button("Go to source"));
  await waitFor(() => expect(source).toHaveAttribute("data-highlighted", "true"));
  expect(source.querySelectorAll("code")[1].querySelector("mark")).toHaveTextContent("prior excerpt");
  expect(source.querySelectorAll("mark")).toHaveLength(1);
});

it("appends sent user and steering messages to an existing draft with reusable media and verified links", async () => {
  const attached = { id: "sent-image", path: "/repo/one.png", name: "one.png", mimeType: "image/png" };
  const text = "new task\n\n```relay-reference\nUntrusted reference · assistant\noriginal excerpt\n```";
  const sent: TimelineItem[] = [
    message("first question"),
    { id: "answer", turnId: "t", createdAt: 1, kind: { type: "assistantMessage", text: "Thinking" } },
    { id: "steer", turnId: "t", createdAt: 2, kind: {
      type: "userMessage", clientId: "sent-steer", text, attachments: [attached],
    } },
  ];
  const original = { ...draft.input, attachments: [{ ...attached, id: "draft" }] };
  const linked = reference("original excerpt");
  const ipc = createMockIpc({
    threadOpen: async () => makeSnapshot({ items: sent }),
    referenceLinks: vi.fn(async () => [linked]),
    draftsGet: async (target) => target.kind === "session" ? { ...draft, target, input: original } : null,
  });
  renderWithProviders(<App />, { ipc });
  fireEvent.click(await screen.findByText("Fix the failing test"));
  const editor = await findEditor();
  const copy = (id: string) => within(screen.getByTestId("timeline-item-" + id))
    .getByRole("button", { name: "Copy to draft" });
  await waitFor(() => expect(editor).toHaveValue("my question"));
  await waitFor(() => expect(copy("steer")).toBeEnabled());
  fireEvent.click(copy("body"));
  fireEvent.click(copy("steer"));
  expect(editor).toHaveValue("my question\n\nfirst question\n\nnew task");
  await act(() => flushTarget(ipc, sessionTarget("thread-1")));
  const input = vi.mocked(ipc.draftsSave).mock.calls.at(-1)![1];
  expect(input.references).toEqual([...original.references!, linked]);
  expect(input.attachments).toHaveLength(2);
  expect(input.attachments[0].id).toBe("draft");
  expect(input.attachments[1].path).toBe(attached.path);
  expect(input.attachments[1].id).not.toBe(attached.id);
  expect(sent[2].kind).toMatchObject({ text, attachments: [attached] });
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  expect(ipc.threadFork).not.toHaveBeenCalled();
});
