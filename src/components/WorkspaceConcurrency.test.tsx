import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { projectTarget } from "../lib/conversations";
import type { Draft, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSnapshot, sampleSettings } from "../test/mockIpc";
import { pasteImages } from "../test/pasteImages";
import { renderWithProviders } from "../test/render";
import { findEditor, gate, openFirst, projectsList, select } from "../test/workspace";
import { Workspace } from "./Workspace";

beforeEach(() => {
  useAppStore.getState().reset();
  useThreadStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

it.each(["draft", "image"])("appends a paste to the stored draft when the %s loads first", async (first) => {
  const reading = gate();
  const saving = gate();
  const old: Draft = {
    target: projectTarget(1), revision: 1, updatedAt: 1,
    input: {
      text: "keep this",
      attachments: [{ id: "old", path: "/tmp/old.png", name: "old.png", mimeType: "image/png" }],
    },
  };
  const ipc = createMockIpc({
    draftsGet: async () => { await reading.wait; return old; },
    attachmentSave: vi.fn(async (name: string) => {
      await saving.wait;
      return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  pasteImages(input, "pasted.png");
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
  if (first === "draft") {
    await act(async () => reading.release());
    await screen.findByText("old.png");
    await act(async () => saving.release());
  } else {
    await act(async () => saving.release());
    fireEvent.blur(window);
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    await act(async () => reading.release());
  }
  await screen.findByText("pasted.png");
  expect(input).toHaveValue(old.input.text);
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalled());
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(projectTarget(1), { text: old.input.text, attachments: [
    old.input.attachments[0], expect.objectContaining({ name: "pasted.png" }),
  ] });
});

it("keeps the selected project when a first send waits for a draft save before IPC", async () => {
  const saving = gate();
  const ipc = createMockIpc({
    projectsList,
    draftsSave: vi.fn<RelayIpc["draftsSave"]>(async (target, { text, attachments }) => {
      await saving.wait;
      return { target, revision: 2, input: { text, attachments }, updatedAt: 2 };
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "first" } });
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledOnce());
  fireEvent.keyDown(input, { key: "Enter" });
  select(2);
  expect(ipc.threadStart).not.toHaveBeenCalled();
  await act(async () => saving.release());
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledOnce());
  expect(useAppStore.getState()).toMatchObject({ activeProjectId: 2, activeThreadId: null });
});

it("keeps Read only when an older Plan mode check finishes after leaving and returning", async () => {
  const validation = gate();
  const snapshot = makeSnapshot();
  snapshot.options.approvalPreset = "workspaceWrite";
  let stored = snapshot.options;
  let seq = snapshot.seq;
  const ipc = createMockIpc({
    projectsList,
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => {
      if (options.planMode) await validation.wait;
      stored = options;
      return { options, seq: ++seq };
    }),
  });
  useThreadStore.getState().upsertSnapshot(snapshot);
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  const plan = await screen.findByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(plan);
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledOnce());
  select(2);
  await findEditor();
  openFirst();
  fireEvent.click(await screen.findByRole("button", { name: /Approval/ }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Read only" }));
  await act(async () => validation.release());
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledTimes(2));
  expect(stored).toMatchObject({ approvalPreset: "readOnly", planMode: true });
});

it("reports failed image saves after a project switch and return", async () => {
  const saving = gate();
  const ipc = createMockIpc({
    projectsList,
    attachmentSave: vi.fn(async () => { await saving.wait; throw new Error("image save failed"); }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "message" } });
  pasteImages(input, "pasted.png");
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
  select(2);
  await waitFor(() => expect(screen.getByRole("textbox", { name: "Message Codex…" })).toHaveValue(""));
  select(1);
  await screen.findByDisplayValue("message");
  await act(async () => saving.release());
  expect(await screen.findByRole("alert")).toHaveTextContent("image save failed");
});

it.each([
  { shortcut: "Enter", ctrlKey: false, metaKey: false },
  { shortcut: "Ctrl+Enter", ctrlKey: true, metaKey: false },
  { shortcut: "Cmd+Enter", ctrlKey: false, metaKey: true },
])("explains a running /compact rejection on $shortcut while Plan is pending", async ({ ctrlKey, metaKey }) => {
  const saving = gate();
  const ipc = createMockIpc({
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => {
      await saving.wait;
      return { options, seq: 2 };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "running", activeTurnId: "turn-1" }));
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  const plan = await screen.findByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(plan);
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledOnce());
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "/compact" } });
  fireEvent.keyDown(input, { key: "Enter", ctrlKey, metaKey });
  const message = screen.queryByRole("alert")?.textContent;
  await act(async () => saving.release());
  expect(input).toHaveValue("/compact");
  expect(ipc.threadCompact).not.toHaveBeenCalled();
  expect(ipc.threadSend).not.toHaveBeenCalled();
  expect(ipc.threadSteer).not.toHaveBeenCalled();
  expect(message).toEqual("Wait for the current turn to finish before running /compact.");
});

it.each([true, false])("waits for a replacement paste before resetting options (success %s)", async (success) => {
  const saving = gate();
  const options = { ...makeSnapshot().options, planMode: true };
  const image = { id: "new", name: "new.png", path: "/tmp/new.png", mimeType: "image/png" };
  const ipc = createMockIpc({
    draftsGet: async () => ({ target: projectTarget(1), revision: 1, input: { text: "old", attachments: [], options }, updatedAt: 1 }),
    attachmentSave: vi.fn(async () => {
      await saving.wait;
      if (!success) throw new Error("Paste failed");
      return image;
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await screen.findByDisplayValue("old");
  pasteImages(input, image.name);
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
  fireEvent.change(input, { target: { value: "" } });
  await act(async () => saving.release());
  fireEvent.blur(window);
  const plan = screen.getByRole("button", { name: "Plan mode" });
  if (success) {
    expect(plan).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "", attachments: [image], options }));
    expect(ipc.draftsClear).not.toHaveBeenCalled();
  } else {
    expect(plan).toHaveAttribute("aria-pressed", "false");
    await waitFor(() => expect(ipc.draftsClear).toHaveBeenCalledWith(projectTarget(1)));
  }
});

it("keeps the saved attachment and options if the user types after pasting during the initial read", async () => {
  const reading = gate();
  const old: Draft = {
    target: projectTarget(1), revision: 1, updatedAt: 1,
    input: {
      text: "old text",
      options: { ...makeSnapshot().options, planMode: true },
      attachments: [{ id: "old", path: "/tmp/old.png", name: "old.png", mimeType: "image/png" }],
    },
  };
  const ipc = createMockIpc({
    draftsGet: async () => { await reading.wait; return old; },
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  pasteImages(input, "new.png");
  await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
  fireEvent.change(input, { target: { value: "edited" } });
  await act(async () => { fireEvent.blur(window); });
  expect(ipc.draftsSave).not.toHaveBeenCalled();
  await act(async () => reading.release());
  await screen.findByText("new.png");
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalled());
  expect(ipc.draftsSave).toHaveBeenLastCalledWith(projectTarget(1), { text: "edited", attachments: [
    old.input.attachments[0], expect.objectContaining({ name: "new.png" }),
  ], options: old.input.options });
});

it("retries a failed initial read before saving more edits over stored images", async () => {
  const reading = gate();
  const image = { id: "old", path: "/tmp/old.png", name: "old.png", mimeType: "image/png" };
  const ipc = createMockIpc({
    draftsGet: vi.fn<RelayIpc["draftsGet"]>()
      .mockImplementationOnce(async () => { await reading.wait; throw new Error("Read failed"); })
      .mockResolvedValue({ target: projectTarget(1), revision: 1, input: { text: "old", attachments: [image] }, updatedAt: 1 }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "editing" } });
  await act(async () => reading.release());
  expect(await screen.findByRole("alert")).toHaveTextContent("Read failed");
  expect(ipc.draftsSave).not.toHaveBeenCalled();
  fireEvent.change(input, { target: { value: "edited" } });
  await screen.findByText("old.png");
  fireEvent.blur(window);
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledExactlyOnceWith(projectTarget(1), { text: "edited", attachments: [image] }));
});

it("reports uncertain delivery after returning to the draft before first send settles", async () => {
  const starting = gate();
  const ipc = createMockIpc({
    projectsList,
    threadStart: vi.fn(async () => {
      await starting.wait;
      throw { code: "thread.delivery_uncertain", message: "Delivery is uncertain.", detail: null };
    }),
  });
  select(1);
  renderWithProviders(<Workspace />, { ipc });
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "message" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledOnce());
  select(2);
  await waitFor(() => expect(screen.getByRole("textbox", { name: "Message Codex…" })).toHaveValue(""));
  select(1);
  await screen.findByDisplayValue("message");
  await act(async () => starting.release());
  await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledOnce());
  expect(screen.queryByRole("alert")?.textContent ?? useAppStore.getState().toast?.message)
    .toEqual("Delivery is uncertain. Check the conversation before resending.");
});

it("explains an idle /compact blocked by a pending options change", async () => {
  const saving = gate();
  const ipc = createMockIpc({
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => {
      await saving.wait;
      return { options, seq: 2 };
    }),
  });
  useThreadStore.getState().upsertSnapshot(makeSnapshot({ status: "idle" }));
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  const plan = await screen.findByRole("button", { name: "Plan mode" });
  await waitFor(() => expect(plan).toBeEnabled());
  fireEvent.click(plan);
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledOnce());
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "/compact" } });
  fireEvent.keyDown(input, { key: "Enter" });
  const feedback = screen.queryByRole("alert")?.textContent;
  await act(async () => saving.release());
  expect(input).toHaveValue("/compact");
  expect(ipc.threadCompact).not.toHaveBeenCalled();
  expect(feedback).toEqual("Wait for the current action to finish before running /compact.");
});

it("does not send under Workspace write while Read only is saving across remounts", async () => {
  const validation = gate();
  const snapshot = makeSnapshot();
  snapshot.options = { ...snapshot.options, approvalPreset: "workspaceWrite", planMode: true };
  let stored = snapshot.options;
  const ipc = createMockIpc({
    projectsList,
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => {
      await validation.wait;
      stored = options;
      return { options, seq: snapshot.seq + 1 };
    }),
  });
  useThreadStore.getState().upsertSnapshot(snapshot);
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: /Approval/ }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Read only" }));
  await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledOnce());
  select(2);
  await findEditor();
  openFirst();
  const input = await findEditor();
  fireEvent.change(input, { target: { value: "next" } });
  await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
  const earlyCalls = vi.mocked(ipc.threadSend).mock.calls.slice();
  await act(async () => validation.release());
  expect(stored.approvalPreset).toBe("readOnly");
  expect(earlyCalls).toEqual([]);
  expect(input).toHaveValue("next");
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => expect(ipc.threadSend).toHaveBeenCalledExactlyOnceWith("thread-1", "next", []));
});

it.each(["before failure", "during retry", "after retry"])(
  "keeps a paste saved %s when typing retries a failed draft read", async (timing) => {
    const reading = gate();
    const retry = gate();
    const upload = gate();
    const image = { id: "old", path: "/tmp/old.png", name: "old.png", mimeType: "image/png" };
    const ipc = createMockIpc({
      draftsGet: vi.fn<RelayIpc["draftsGet"]>()
        .mockImplementationOnce(async () => { await reading.wait; throw new Error("Read failed"); })
        .mockImplementation(async () => {
          await retry.wait;
          return { target: projectTarget(1), revision: 1, input: { text: "old", attachments: [image] }, updatedAt: 1 };
        }),
      attachmentSave: vi.fn(async (name: string) => {
        await upload.wait;
        return { id: name, name, path: "/tmp/" + name, mimeType: "image/png" };
      }),
    });
    select(1);
    renderWithProviders(<Workspace />, { ipc });
    const editor = await findEditor();
    pasteImages(editor, "pasted.png");
    await waitFor(() => expect(ipc.attachmentSave).toHaveBeenCalledOnce());
    if (timing === "before failure") await act(async () => upload.release());
    await act(async () => reading.release());
    expect(await screen.findByRole("alert")).toHaveTextContent("Read failed");
    fireEvent.change(editor, { target: { value: "new text" } });
    await waitFor(() => expect(ipc.draftsGet).toHaveBeenCalledTimes(2));
    if (timing === "during retry") await act(async () => upload.release());
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    await act(async () => retry.release());
    await screen.findByText("old.png");
    if (timing === "after retry") await act(async () => upload.release());
    await screen.findByText("pasted.png");
    fireEvent.blur(window);
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenLastCalledWith(projectTarget(1), { text: "new text", attachments: [
      image, expect.objectContaining({ name: "pasted.png" }),
    ] }));
  },
);

it("keeps Refresh history available after recovering a crash snapshot", async () => {
  const ipc = createMockIpc({
    threadResync: vi.fn(async () => makeSnapshot({ seq: 10, status: "idle" })),
  });
  const store = useThreadStore.getState();
  store.upsertSnapshot(makeSnapshot({ seq: 1, status: "waitingApproval" }));
  openFirst();
  renderWithProviders(<Workspace />, { ipc });
  await findEditor();
  const lastError = "Codex app-server exited unexpectedly";
  act(() => {
    store.applyEvent("thread-1", 9, {
      type: "snapshot", snapshot: makeSnapshot({ seq: 9, status: "error", lastError }),
    });
  });
  expect(await screen.findByText(lastError)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Refresh history" }));
  await waitFor(() => expect(screen.queryByText(lastError)).not.toBeInTheDocument());
  expect(ipc.threadResync).toHaveBeenCalledExactlyOnceWith("thread-1");
});
