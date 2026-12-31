import { togglePlan } from "../test/commands";
import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { independentTarget, projectTarget, sessionTarget } from "../lib/conversations";
import type { DraftInput, FileSearchResult, RelayIpc, ThreadSnapshot } from "../lib/ipc";
import { useThreadStore } from "../stores/threadStore";
import { useAppStore } from "../stores/appStore";
import { createMockIpc, makeSnapshot, sampleModes, sampleModels, sampleSettings } from "../test/mockIpc";
import { pasteImages } from "../test/pasteImages";
import { renderWithProviders } from "../test/render";
import { Composer, type ComposerProps } from "./Composer";

function pickedImage(name: string) {
  return vi.fn(async () => ({
    attachments: [{ id: "chosen", path: "/tmp/" + name, name, mimeType: "image/png" }], error: null,
  }));
}

function baseProps(overrides: Partial<ComposerProps> = {}): ComposerProps {
  return {
    target: overrides.snapshot === null ? projectTarget(1) : sessionTarget(overrides.snapshot?.threadId ?? "thread-1"),
    snapshot: makeSnapshot(),
    draft: null,
    defaults: { model: null, thinking: null, approvalPreset: null },
    models: sampleModels,
    collaborationModes: sampleModes,
    ...overrides,
  };
}

describe("Composer", () => {
  beforeEach(() => {
    useThreadStore.getState().reset();
    useAppStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  });

  it("sends on Enter while idle and respects Shift+Enter and IME composition", async () => {
    const props = baseProps();
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });

    fireEvent.change(input, { target: { value: "  hello world  " } });
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();

    fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();

    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "send" }));
    expect(ipc.draftsSave).toHaveBeenCalledWith(sessionTarget("thread-1"), { text: "  hello world  ", attachments: [] });
    expect(input).toHaveValue("");
  });

  it("lets the runtime route Enter and steers with Ctrl+Enter while a turn is running", async () => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });

    fireEvent.change(input, { target: { value: "follow up" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "send" }));
    await waitFor(() => expect(input).toHaveValue(""));

    fireEvent.change(input, { target: { value: "change course" } });
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "steer", expectedTurnId: "turn-1" }));
  });

  it("exposes a keyboard-accessible delivery menu only during a turn", async () => {
    const props = baseProps();
    const view = renderWithProviders(<Composer {...props} />);
    const { ipc } = view;
    expect(screen.queryByRole("button", { name: "Choose how to deliver the message" })).not.toBeInTheDocument();
    view.rerender(<Composer {...props} snapshot={makeSnapshot({ status: "running", activeTurnId: "turn-1" })} />);
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "adjust" } });
    const trigger = screen.getByRole("button", { name: "Choose how to deliver the message" });
    fireEvent.click(trigger);
    const [queue, steer] = screen.getAllByRole("menuitem");
    expect(queue).toHaveFocus();
    fireEvent.keyDown(queue, { key: "ArrowDown" });
    expect(steer).toHaveFocus();
    fireEvent.keyDown(steer, { key: "Escape" });
    expect(trigger).toHaveFocus();
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.click(trigger);
    fireEvent.click(screen.getByRole("menuitem", { name: /Steer/ }));
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "steer", expectedTurnId: "turn-1" }));
  });

  it("intercepts exact /compact while idle, running and in a draft", async () => {
    const idle = baseProps();
    const view = renderWithProviders(<Composer {...idle} />);
    const { ipc } = view;
    let input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "  /compact  " } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledTimes(1));
    expect(ipc.draftsSave).toHaveBeenCalledWith(sessionTarget("thread-1"), expect.objectContaining({ text: "  /compact  " }));

    const running = baseProps({
      snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }),
    });
    view.rerender(<Composer {...running} />);
    input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Wait for the current turn to finish before running /compact.")).toBeInTheDocument();
    expect(ipc.threadSubmitDraft).toHaveBeenCalledTimes(1);

    const draft = baseProps({ snapshot: null });
    view.rerender(<Composer {...draft} />);
    input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Start the thread before running /compact.")).toBeInTheDocument();
    expect(ipc.threadStart).not.toHaveBeenCalled();
  });

  it("does not treat /compact with attachments as the compact command", async () => {
    const ipc = createMockIpc({ attachmentAdd: pickedImage("picture.png") });
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
    fireEvent.click(screen.getByRole("button", { name: "Add image" }));
    expect(await screen.findByText("picture.png")).toBeInTheDocument();
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(ipc.draftsSave).toHaveBeenCalledWith(sessionTarget("thread-1"), { text: "/compact", attachments: [
        expect.objectContaining({ path: "/tmp/picture.png" }),
      ] }),
    );
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", 1, { type: "send" }));
  });

  it("starts a new thread from a draft and restores saved draft text", async () => {
    const props = baseProps({
      snapshot: null,
      draft: { target: projectTarget(1), revision: 1, input: { text: "saved draft", attachments: [] }, updatedAt: 1 },
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    expect(input).toHaveValue("saved draft");
    fireEvent.change(input, { target: { value: "first message" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first message", attachments: [] }, expect.any(Number)));
  });

  it("previews project defaults without converting them into draft or first-turn overrides", async () => {
    const configured = {
      ...sampleModels[0], id: "configured", model: "configured", displayName: "Configured model",
      isDefault: false, supportedReasoningEfforts: [
        ...sampleModels[0].supportedReasoningEfforts, { reasoningEffort: "xhigh", description: "Extra high" },
      ],
    };
    const props = baseProps({
      snapshot: null, models: [...sampleModels, configured],
      defaults: { model: "configured", thinking: "xhigh", approvalPreset: "autoReview" },
    });
    const view = renderWithProviders(<Composer {...props} />);
    const { ipc } = view;
    expect(await screen.findByRole("button", { name: "Model, Configured model" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, Extra high" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Approve for me · Codex default" })).toBeEnabled();
    const input = screen.getByRole("textbox");
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.blur(window);
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [] }));
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [] }, expect.any(Number)));
    const snapshot = makeSnapshot({
      effectiveModel: "configured",
      effectiveReasoningEffort: "xhigh",
      codexApprovalPreset: "autoReview",
      options: { ...makeSnapshot().options, approvalPreset: "codexDefault" },
    });
    view.rerender(<Composer {...props} snapshot={snapshot} />);
    expect(screen.getByRole("button", { name: "Model, Configured model" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, Extra high" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Approve for me · Codex default" })).toBeEnabled();
  });

  it("keeps manual choices when config arrives late and respects an explicit Relay approval default", async () => {
    const props = baseProps({ snapshot: null, defaults: undefined, defaultApprovalPreset: "readOnly" });
    const { ipc, rerender } = renderWithProviders(<Composer {...props} />);
    expect(screen.getByRole("button", { name: "Thinking level, Codex default" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: /Model/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "GPT-5.2" }));
    fireEvent.click(screen.getByRole("button", { name: /Thinking level/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "High" }));
    rerender(<Composer {...props} defaults={{
      model: "configured", thinking: "xhigh", approvalPreset: "workspaceWrite",
    }} />);
    fireEvent.click(screen.getByRole("button", { name: "Approval, Read only" }));
    fireEvent.click(await screen.findByRole("menuitemradio", { name: "Workspace write · Codex default" }));
    expect(screen.getByRole("button", { name: "Model, GPT-5.2" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [], options: {
      model: "gpt-5.2", thinking: "high", approvalPreset: "codexDefault", planMode: false,
    } }, expect.any(Number)));
  });

  it("sends the displayed effort when the chosen model cannot use the project effort", async () => {
    const props = baseProps({
      snapshot: null, defaults: { model: "configured", thinking: "xhigh", approvalPreset: null },
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    fireEvent.click(await screen.findByRole("button", { name: "Model, configured" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "GPT-5.2" }));
    expect(screen.getByRole("button", { name: "Thinking level, Medium" })).toBeEnabled();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), {
      text: "first", attachments: [],
      options: expect.objectContaining({ model: "gpt-5.2", thinking: "medium" }),
    }, expect.any(Number)));
  });

  it("sends the four selections with the first message even before the draft save fires", async () => {
    const { ipc } = renderWithProviders(<Composer {...baseProps({ snapshot: null })} />);
    const input = screen.getByRole("textbox");
    fireEvent.click(screen.getByRole("button", { name: /Model/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "GPT-5.2" }));
    fireEvent.click(screen.getByRole("button", { name: /Thinking level/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "High" }));
    fireEvent.click(screen.getByRole("button", { name: /Approval/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Workspace write" }));
    togglePlan();
    fireEvent.blur(window);
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    expect(ipc.threadSetOptions).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    fireEvent.change(input, { target: { value: "  first  " } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(projectTarget(1), { text: "first", attachments: [], options: {
      model: "gpt-5.2", thinking: "high", approvalPreset: "workspaceWrite", planMode: true,
    } }, expect.any(Number)));
    await waitFor(() => expect(input).toHaveValue(""));
    expect(screen.queryByText("Plan mode")).toBeNull();
    expect(screen.getByRole("button", { name: "Approval, Codex default" })).toBeEnabled();
  });

  it("keeps empty-editor selections local and discards them on unmount", () => {
    const props = baseProps({ snapshot: null });
    const { ipc, unmount } = renderWithProviders(<Composer {...props} />);
    togglePlan();
    expect(screen.queryByText("Plan mode")).toBeVisible();
    unmount();
    renderWithProviders(<Composer {...props} />, { ipc });
    expect(screen.queryByText("Plan mode")).toBeNull();
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    expect(ipc.draftsClear).not.toHaveBeenCalled();
  });

  it("keeps Plan but resets access and model choices when the last content is removed", async () => {
    const options = { ...makeSnapshot().options, model: "gpt-5.2", thinking: "high", planMode: true };
    const attachments = [{ id: "1", name: "one.png", path: "/tmp/one.png", mimeType: "image/png" }];
    const props = baseProps({
      snapshot: null, defaultApprovalPreset: "workspaceWrite",
      draft: { target: projectTarget(1), revision: 1, input: { text: "first", attachments, options }, updatedAt: 1 },
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    expect(screen.getByRole("button", { name: "Approval, Read only" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    fireEvent.change(screen.getByRole("textbox"), { target: { value: " " } });
    fireEvent.blur(window);
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: " ", attachments, options }));
    fireEvent.click(screen.getByRole("button", { name: "Remove attachment" }));
    fireEvent.blur(window);
    await waitFor(() => expect(ipc.draftsClear).toHaveBeenCalledWith(projectTarget(1)));
    expect(screen.getByText("Plan mode")).toBeVisible();
    expect(screen.getByRole("button", { name: "Approval, Workspace write" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, Medium" })).toBeEnabled();
  });

  it("clears unsupported draft effort and allows returning to the app approval default", async () => {
    const options = { ...makeSnapshot().options, thinking: "high" };
    const other = { ...sampleModels[0], id: "other", model: "other", displayName: "Other",
      isDefault: false, supportedReasoningEfforts: sampleModels[0].supportedReasoningEfforts.slice(0, 1) };
    const props = baseProps({
      snapshot: null, defaultApprovalPreset: "workspaceWrite", models: [...sampleModels, other],
      draft: { target: projectTarget(1), revision: 1, input: { text: "saved", attachments: [], options }, updatedAt: 1 },
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    fireEvent.click(screen.getByRole("button", { name: /Model/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Other" }));
    fireEvent.click(screen.getByRole("button", { name: /Approval/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "App default" }));
    expect(screen.getByRole("button", { name: "Approval, Workspace write" })).toBeEnabled();
    fireEvent.blur(window);
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenLastCalledWith(projectTarget(1), { text: "saved", attachments: [], options: {
      model: "other", thinking: null, approvalPreset: null, planMode: false,
    } }));
  });

  it("requires turning off an unavailable restored Plan before sending", async () => {
    const options = { ...makeSnapshot().options, planMode: true };
    const props = baseProps({
      snapshot: null, collaborationModes: [],
      draft: { target: projectTarget(1), revision: 1, input: { text: "saved", attachments: [], options }, updatedAt: 1 },
    });
    const { ipc, rerender } = renderWithProviders(<Composer {...props} collaborationModes={undefined} />);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    rerender(<Composer {...props} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Plan mode is unavailable");
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    expect(ipc.threadStart).not.toHaveBeenCalled();
    togglePlan();
    expect(screen.queryByText("Plan mode")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "saved", attachments: [], options: { ...options, planMode: false } }, expect.any(Number)));
  });

  it("flushes the latest draft when the composer unmounts", async () => {
    const view = renderWithProviders(<Composer {...baseProps({ snapshot: null })} />);
    const { ipc } = view;
    fireEvent.change(screen.getByRole("textbox", { name: "Message Codex…" }), {
      target: { value: "unsent draft" },
    });
    view.unmount();
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "unsent draft", attachments: [] }));
  });

  it("does not restore a draft after the first thread start succeeds and unmounts", async () => {
    let unmountNow: (() => void) | null = null;
    const threadStart = vi.fn(async () => {
      unmountNow?.();
      return makeSnapshot();
    });
    const ipc = createMockIpc({ threadStart });
    const view = renderWithProviders(<Composer {...baseProps({ snapshot: null })} />, { ipc });
    unmountNow = view.unmount;
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "first message" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first message", attachments: [] }, expect.any(Number)));
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(ipc.draftsSave).toHaveBeenCalledTimes(1);
  });

  it("keeps and persists the draft when starting a thread fails", async () => {
    const threadStart = vi.fn(async () => {
      throw new Error("start failed");
    });
    const ipc = createMockIpc({ threadStart });
    renderWithProviders(<Composer {...baseProps({ snapshot: null })} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "keep me" } });
    togglePlan();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "keep me", attachments: [], options: {
      model: null, thinking: null, approvalPreset: null, planMode: true,
    } }));
    expect(input).toHaveValue("keep me");
  });

  it.each(["starting", "running", "waitingInput", "waitingApproval"] as const)(
    "locks model, permissions and Plan while %s but accepts the next thinking level", async (status) => {
      const props = baseProps({ snapshot: makeSnapshot({ status }) });
      const { ipc } = renderWithProviders(<Composer {...props} />);
      expect(screen.getByRole("button", { name: /Model,/ })).toBeDisabled();
      expect(screen.getByRole("button", { name: /Approval,/ })).toBeDisabled();
      togglePlan();
      expect(screen.getByRole("textbox")).toHaveValue("/plan");
      expect(ipc.threadSetOptions).not.toHaveBeenCalled();
      fireEvent.click(screen.getByRole("button", { name: /Thinking level,/ }));
      fireEvent.click(screen.getByRole("menuitemradio", { name: "High" }));
      await waitFor(() => expect(ipc.threadSetOptions).toHaveBeenCalledWith("thread-1", {
        ...props.snapshot!.options, thinking: "high",
      }));
    },
  );

  it("removes queued messages and updates approval, plan mode and model options", async () => {
    const props = baseProps({
      snapshot: makeSnapshot({
        queue: [
          { id: 7, threadId: "thread-1", text: "queued item", attachments: [], createdAt: 1, orderIndex: 1, deliveryUncertain: false },
        ],
      }),
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);

    fireEvent.click(screen.getByRole("button", { name: "Remove queued message" }));
    await waitFor(() => expect(ipc.threadQueueRemove).toHaveBeenCalledWith("thread-1", 7));

    togglePlan();
    await waitFor(() =>
      expect(ipc.threadSetOptions).toHaveBeenCalledWith("thread-1", {
        model: null,
        thinking: null,
        approvalPreset: "readOnly",
        planMode: true,
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: /Model/ }));
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("Codex default");
    fireEvent.click(screen.getByRole("menuitemradio", { name: "GPT-5.2" }));
    await waitFor(() =>
      expect(ipc.threadSetOptions).toHaveBeenLastCalledWith("thread-1", {
        model: "gpt-5.2",
        thinking: null,
        approvalPreset: "readOnly",
        planMode: false,
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: /Approval/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Workspace write" }));
    await waitFor(() =>
      expect(ipc.threadSetOptions).toHaveBeenLastCalledWith("thread-1", {
        model: null,
        thinking: null,
        approvalPreset: "workspaceWrite",
        planMode: false,
      }),
    );
  });

  it.each([
    { command: "/model", trigger: /^Model,/, option: "GPT-5.2", update: { model: "gpt-5.2" } },
    { command: "/model", trigger: /^Thinking level,/, option: "High", update: { thinking: "high" } },
    { command: "/permissions", trigger: /^Approval,/, option: "Workspace write", update: { approvalPreset: "workspaceWrite" } },
  ])("keeps $option inside the $command dialog for selection and keyboard dismissal", async ({
    command, trigger, option, update,
  }) => {
    const user = userEvent.setup();
    const { ipc } = renderWithProviders(<Composer {...baseProps()} />);
    const editor = screen.getByRole("textbox");
    await user.type(editor, command + "{Enter}");
    const dialog = await screen.findByRole("dialog", { name: command });
    const choice = within(dialog).getByRole("button", { name: trigger });
    await user.click(choice);
    expect(within(dialog).getByRole("menuitemradio", { checked: true })).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(choice).toHaveFocus();
    expect(ipc.threadSetOptions).not.toHaveBeenCalled();
    await user.click(choice);
    await user.click(within(dialog).getByRole("menuitemradio", { name: option }));
    expect(ipc.threadSetOptions).toHaveBeenCalledExactlyOnceWith("thread-1", expect.objectContaining(update));
    expect(choice).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(editor).toHaveFocus();
  });

  it("navigates levels from the current choice and restores focus after selection or dismissal", async () => {
    const user = userEvent.setup();
    const options = { ...makeSnapshot().options, thinking: "medium" };
    const props = baseProps({ snapshot: makeSnapshot({ options }) });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const trigger = screen.getByRole("button", { name: "Thinking level, Medium" });
    trigger.focus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("menuitemradio", { name: "Medium", checked: true })).toHaveFocus();
    await user.keyboard("{ArrowDown}{Escape}");
    expect(ipc.threadSetOptions).not.toHaveBeenCalled();
    expect(trigger).toHaveFocus();
    await user.keyboard("{Enter}{End}{Enter}");
    expect(ipc.threadSetOptions).toHaveBeenCalledWith("thread-1", { ...options, thinking: "high" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(trigger).toHaveFocus();
    await user.keyboard("{Enter}{Home}{Enter}");
    expect(ipc.threadSetOptions).toHaveBeenLastCalledWith("thread-1", { ...options, thinking: null });
  });

  it("renders the selected model's Codex levels in order and sends their original identifiers", async () => {
    const user = userEvent.setup();
    const levels = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent", "future-mode"];
    const model = {
      ...sampleModels[0], id: "extended", model: "extended", displayName: "Extended",
      isDefault: false,
      supportedReasoningEfforts: levels.map((reasoningEffort) => ({
        reasoningEffort, description: `About ${reasoningEffort}`,
      })),
    };
    const options = { ...makeSnapshot().options, model: model.id, thinking: "ultra" };
    const props = baseProps({ models: [...sampleModels, model], snapshot: makeSnapshot({ options }) });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const trigger = screen.getByRole("button", { name: "Thinking level, Ultra" });
    await user.click(trigger);
    expect(screen.getAllByRole("menuitemradio").map((item) => item.textContent)).toEqual([
      "Codex default", "Low", "Medium", "High", "Extra high", "Max", "Ultra", "Persistent", "future-mode",
    ]);
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("Ultra");
    const persistent = screen.getByRole("menuitemradio", { name: "Persistent" });
    expect(persistent).toHaveAttribute("title", "About persistent");
    await user.click(persistent);
    expect(ipc.threadSetOptions).toHaveBeenLastCalledWith("thread-1", { ...options, thinking: "persistent" });
    await user.click(trigger);
    await user.click(screen.getByRole("menuitemradio", { name: "future-mode" }));
    expect(ipc.threadSetOptions).toHaveBeenLastCalledWith("thread-1", { ...options, thinking: "future-mode" });
  });

  it("does not borrow levels from another model or show a stale effective level", async () => {
    const user = userEvent.setup();
    const props = baseProps({ snapshot: makeSnapshot({ effectiveReasoningEffort: "persistent" }) });
    const view = renderWithProviders(<Composer {...props} />);
    await user.click(screen.getByRole("button", { name: "Thinking level, Medium" }));
    expect(screen.queryByRole("menuitemradio", { name: "Persistent" })).toBeNull();
    await user.keyboard("{Escape}");
    view.rerender(<Composer {...props} snapshot={makeSnapshot({ effectiveModel: "unlisted" })} />);
    expect(screen.getByRole("button", { name: /Thinking level/ })).toBeDisabled();
  });

  it("matches model aliases, preserves unlisted levels and replaces incompatible effort on a model change", async () => {
    const user = userEvent.setup();
    const options = { ...makeSnapshot().options, model: "alias", thinking: "custom" };
    const props = baseProps({
      snapshot: makeSnapshot({ options, effectiveReasoningEffort: "custom" }),
      models: [
        { ...sampleModels[0], model: "alias" },
        { ...sampleModels[0], id: "hidden", model: "hidden", displayName: "Hidden", hidden: true },
        { ...sampleModels[0], id: "other", model: "other", displayName: "Other" },
      ],
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    await user.click(screen.getByRole("button", { name: /Thinking level/ }));
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("custom");
    await user.click(screen.getByRole("button", { name: "Model, GPT-5.2" }));
    expect(screen.queryByRole("menu", { name: "Thinking level" })).toBeNull();
    expect(screen.queryByText("Hidden")).toBeNull();
    await user.click(screen.getByRole("menuitemradio", { name: "GPT-5.2", checked: true }));
    expect(ipc.threadSetOptions).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: /Model/ }));
    await user.click(screen.getByRole("menuitemradio", { name: "Other" }));
    expect(ipc.threadSetOptions).toHaveBeenCalledWith("thread-1", { ...options, model: "other", thinking: "medium" });
  });

  it("locates models by name without changing the selection until confirmed", async () => {
    const user = userEvent.setup();
    const props = baseProps({
      models: [
        ...sampleModels,
        { ...sampleModels[0], id: "other", model: "other", displayName: "GPT-5.3" },
      ],
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    await user.click(screen.getByRole("button", { name: /Model/ }));
    await user.keyboard("gpt-5.3");
    expect(screen.getByRole("menuitemradio", { name: "GPT-5.3" })).toHaveFocus();
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("Codex default");
    expect(ipc.threadSetOptions).not.toHaveBeenCalled();
    await user.keyboard("{Enter}");
    expect(ipc.threadSetOptions).toHaveBeenCalledWith("thread-1", expect.objectContaining({ model: "other" }));
  });

  it("disables plan mode when Codex does not advertise a plan preset", () => {
    renderWithProviders(
      <Composer
        {...baseProps({
          collaborationModes: [
            { name: "Default", mode: "default", model: null, reasoningEffort: null },
          ],
        })}
      />,
    );
    togglePlan();
    expect(screen.getByRole("alert")).toHaveTextContent("Plan mode is not available in this Codex installation");
    expect(screen.getByRole("textbox")).toHaveValue("/plan");
  });

  it("accepts a plan collaboration mode identified by its display name", () => {
    renderWithProviders(
      <Composer
        {...baseProps({
          collaborationModes: [
            { name: "Plan", mode: null, model: null, reasoningEffort: null },
          ],
        })}
      />,
    );
    togglePlan();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  describe("images and what the model reads", () => {
    const attachments = [{ id: "1", name: "one.png", path: "/tmp/one.png", mimeType: "image/png" }];
    const textOnly = {
      ...sampleModels[0], id: "text", model: "text", displayName: "Text", isDefault: false, supportsImages: false,
    };
    const models = [...sampleModels, textOnly];
    const options = { model: "text", thinking: null, approvalPreset: null, planMode: false };
    const draftOf = (change: Partial<DraftInput> = {}) => ({
      target: projectTarget(1), revision: 1, input: { text: "look", attachments, options, ...change }, updatedAt: 1,
    });
    const draft = draftOf();
    const refusal = "This model cannot read images";
    // Office programs copy text together with a picture of it.
    const officeCopy = { items: [
      { kind: "string", type: "text/plain" },
      { kind: "file", type: "image/png", getAsFile: () => new File(["data"], "a.png", { type: "image/png" }) },
    ] };
    const queued = {
      id: 7, threadId: "thread-1", text: "look", attachments, createdAt: 1, orderIndex: 0,
      deliveryUncertain: false,
    };
    const onModel = (snapshot: ThreadSnapshot, model: string) =>
      ({ ...snapshot, options: { ...snapshot.options, model }, effectiveModel: model });
    const editor = () => screen.getByRole("textbox", { name: "Message Codex…" });
    // A message leaves some ticks after the key.
    const pressEnter = () => act(async () => { fireEvent.keyDown(editor(), { key: "Enter" }); });
    const choose = (name: string) => {
      fireEvent.click(screen.getByRole("button", { name: /^Model,/ }));
      fireEvent.click(screen.getByRole("menuitemradio", { name }));
    };

    it.each(["a new", "an open"])("offers none in %s thread on a text-only model and explains a pasted one", async (kind) => {
      const open = makeSnapshot();
      const props = baseProps({
        snapshot: kind === "a new" ? null : onModel(open, "text"), models, draft: draftOf({ text: "", attachments: [] }),
      });
      const { ipc, rerender } = renderWithProviders(<Composer {...props} />);
      const button = screen.getByRole("button", { name: "Add image" });
      expect(button).toBeDisabled();
      expect(button).toHaveAttribute("title", expect.stringContaining("cannot read images"));

      expect(fireEvent.paste(editor(), { clipboardData: officeCopy })).toBe(true);
      expect(screen.queryByRole("alert")).toBeNull();
      pasteImages(editor(), "screenshot.png");
      expect(await screen.findByRole("alert")).toHaveTextContent(refusal);
      expect(ipc.attachmentSave).not.toHaveBeenCalled();

      choose("GPT-5.2");
      await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
      if (kind === "an open") rerender(<Composer {...props} snapshot={open} />);
      expect(button).toBeEnabled();
    });

    it("does not send them to a text-only model and says so once, until the model changes", async () => {
      const { ipc } = renderWithProviders(<Composer {...baseProps({ snapshot: null, models, draft })} />);
      expect(screen.getByRole("alert")).toHaveTextContent(refusal);
      expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
      await pressEnter();
      expect(ipc.threadStart).not.toHaveBeenCalled();
      pasteImages(editor(), "another.png");
      expect(screen.getAllByRole("alert")).toHaveLength(1);

      choose("GPT-5.2");
      await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
      await pressEnter();
      expect(ipc.threadStart).toHaveBeenCalledTimes(1);
    });

    it("goes on without them", async () => {
      const { ipc } = renderWithProviders(<Composer {...baseProps({ snapshot: null, models, draft })} />);
      fireEvent.click(screen.getByRole("button", { name: "Remove attachment" }));
      await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
      await pressEnter();
      expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "look", attachments: [], options }, expect.any(Number));
    });

    // The page cannot judge a model that is not in its list. The backend can.
    it.each(["another model", "no images"])("forgets a refused message after choosing %s", async (change) => {
      const refused = { code: "attachment.images_unsupported", message: "The model for this message cannot read images" };
      const ipc = createMockIpc({ threadStart: vi.fn(async () => { throw refused; }) });
      const unlisted = draftOf({ options: { ...options, model: "unlisted" } });
      renderWithProviders(<Composer {...baseProps({ snapshot: null, models, draft: unlisted })} />, { ipc });
      expect(screen.queryByRole("alert")).toBeNull();
      await pressEnter();
      expect(ipc.threadStart).toHaveBeenCalledTimes(1);
      expect(await screen.findByRole("alert")).toHaveTextContent(refusal);

      if (change === "no images") fireEvent.click(screen.getByRole("button", { name: "Remove attachment" }));
      else choose("GPT-5.2");
      await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    });

    it("holds them until the models are known", async () => {
      const props = baseProps({ snapshot: null, models: undefined, draft });
      const { ipc, rerender } = renderWithProviders(<Composer {...props} />);
      expect(screen.getByRole("status")).toHaveTextContent("Checking whether the model reads images");
      await pressEnter();
      expect(ipc.threadStart).not.toHaveBeenCalled();
      rerender(<Composer {...props} models={models} />);
      expect(screen.getByRole("alert")).toHaveTextContent(refusal);
    });

    it("holds them until the configuration says which model a draft uses", async () => {
      const props = baseProps({
        snapshot: null, models, draft: draftOf({ options: undefined }), defaults: undefined, defaultsPending: true,
      });
      const { ipc, rerender } = renderWithProviders(<Composer {...props} />);
      expect(screen.getByRole("status")).toHaveTextContent("Checking whether the model reads images");
      await pressEnter();
      expect(ipc.threadStart).not.toHaveBeenCalled();
      const defaults = { model: "text", thinking: null, approvalPreset: null };
      rerender(<Composer {...props} defaults={defaults} defaultsPending={false} />);
      expect(screen.getByRole("alert")).toHaveTextContent(refusal);
    });

    it("leaves it to the running turn whether it can be steered with them", async () => {
      const refused = { code: "attachment.images_unsupported_by_turn", message: "The model for this message cannot read images" };
      const ipc = createMockIpc({
        attachmentAdd: pickedImage("one.png"),
        threadSubmitDraft: vi.fn<RelayIpc["threadSubmitDraft"]>()
          .mockRejectedValueOnce(refused).mockResolvedValueOnce({ type: "steered" }),
      });
      const running = makeSnapshot({ status: "running", activeTurnId: "turn-1" });
      const { rerender } = renderWithProviders(<Composer {...baseProps({ snapshot: running, models })} />, { ipc });
      fireEvent.click(screen.getByRole("button", { name: "Add image" }));
      expect(await screen.findByText("one.png")).toBeInTheDocument();

      // The model of the next turn reads images, the one at work does not.
      fireEvent.keyDown(editor(), { key: "Enter", ctrlKey: true });
      expect(await screen.findByRole("alert"))
        .toHaveTextContent("Choose one that can and queue the message for the next turn");
      expect(screen.getByText("one.png")).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: "Remove attachment" }));
      await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());

      // The other way round. Images can still be added for the turn at work.
      rerender(<Composer {...baseProps({ snapshot: onModel(running, "text"), models })} />);
      expect(fireEvent.paste(editor(), { clipboardData: officeCopy })).toBe(true);
      expect(ipc.attachmentSave).not.toHaveBeenCalled();
      pasteImages(editor(), "two.png");
      expect(await screen.findByText("two.png")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Add image" })).toBeEnabled();
      await pressEnter();
      expect(ipc.threadSubmitDraft).toHaveBeenCalledTimes(1);
      fireEvent.click(screen.getByRole("button", { name: "Choose how to deliver the message" }));
      const [queue, steer] = screen.getAllByRole("menuitem");
      expect(queue).toBeDisabled();
      expect(steer).toBeEnabled();
      fireEvent.keyDown(steer, { key: "Escape" });
      fireEvent.keyDown(editor(), { key: "Enter", ctrlKey: true });
      await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledTimes(2));
    });

    it("explains a queued image that waits for another model", () => {
      const plain = { ...queued, id: 8, text: "plain", pause: { type: "images" as const },
        attachments: [{ id: "dir", path: "/repo/docs", name: "docs", mimeType: null }] };
      const waiting = makeSnapshot({ queue: [queued, plain] });
      const { rerender } = renderWithProviders(<Composer {...baseProps({ snapshot: onModel(waiting, "text"), models })} />);
      const note = screen.getByText("Needs a model that reads images");
      expect(note.parentElement).toHaveAttribute("title", expect.stringContaining("until a model that reads images"));
      rerender(<Composer {...baseProps({ snapshot: waiting, models })} />);
      expect(screen.queryByText("Needs a model that reads images")).toBeNull();

      // The backend knows more than the page, for example about models that are not listed.
      const held = makeSnapshot({ queue: [{ ...queued, pause: { type: "images" } }, plain] });
      rerender(<Composer {...baseProps({ snapshot: held, models })} />);
      expect(screen.getAllByText("Needs a model that reads images")).toHaveLength(1);
    });

    it("says what a held image waits for once a model that reads images is chosen", () => {
      const running = makeSnapshot({
        status: "running", activeTurnId: "turn-1", queue: [{ ...queued, pause: { type: "images" } }],
      });
      const { rerender } = renderWithProviders(<Composer {...baseProps({ snapshot: onModel(running, "unlisted"), models })} />);
      expect(screen.getByText("Needs a model that reads images")).toBeInTheDocument();

      // Only for the end of the turn, like every other message.
      rerender(<Composer {...baseProps({ snapshot: running, models })} />);
      expect(screen.queryByText("Needs a model that reads images")).toBeNull();

      const goal = {
        threadId: "thread-1", objective: "Ship", status: "active", tokenBudget: null, tokensUsed: 0,
        timeUsedSeconds: 0, createdAt: 1, updatedAt: 1,
      };
      rerender(<Composer {...baseProps({ snapshot: { ...running, goal }, models })} />);
      expect(screen.queryByText("Waits for the end of the goal")).toBeNull();
    });
  });

  it("adds picked images to attachments and sends them", async () => {
    const ipc = createMockIpc({ attachmentAdd: pickedImage("picture.png") });
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
    fireEvent.click(screen.getByRole("button", { name: "Add image" }));
    expect(await screen.findByText("picture.png")).toBeInTheDocument();
    fireEvent.change(screen.getByRole("textbox", { name: "Message Codex…" }), {
      target: { value: "describe this" },
    });
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Message Codex…" }), {
      key: "Enter",
    });
    await waitFor(() =>
      expect(ipc.draftsSave).toHaveBeenCalledWith(sessionTarget("thread-1"), { text: "describe this", attachments: [
        expect.objectContaining({ path: "/tmp/picture.png", name: "picture.png" }),
      ] }),
    );
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", 1, { type: "send" }));
  });

  it("keeps a single-root file selection when the project primary changes before sending", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "src/main.ts",
        absolutePath: "/repo/src/main.ts",
        fileName: "main.ts",
        root: "/repo",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    const props = baseProps({ folderRevision: 1 });
    const view = renderWithProviders(<Composer {...props} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@src" } });
    expect(await screen.findByRole("button", { name: /src\/main\.ts/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onSearchFiles).toHaveBeenCalledWith(sessionTarget("thread-1"), "src");
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
    view.rerender(<Composer {...props} multiRoot folderRevision={2} />);
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "send" }));
    expect(ipc.draftsSave).toHaveBeenLastCalledWith(sessionTarget("thread-1"), {
      text: "@/repo/src/main.ts ", attachments: [],
    });
  });

  it.each(["draft", "queue"])("uses the selected absolute path in a single-root project %s", async (delivery) => {
    const props = baseProps({
      snapshot: delivery === "draft" ? null : makeSnapshot({ status: "running", activeTurnId: "turn-1" }),
    });
    const ipc = createMockIpc({
      filesSearch: vi.fn(async () => [{
        path: "same.md",
        absolutePath: "/repo one/same.md",
        root: "/repo one",
        fileName: "same.md",
        matchType: "file",
        score: 1,
        indices: null,
      }]),
    });
    renderWithProviders(<Composer {...props} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@same" } });
    fireEvent.click(await screen.findByRole("button", { name: /same\.md/ }));
    const text = '@"/repo one/same.md"';
    if (delivery === "draft") {
      fireEvent.blur(window);
      await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: text + " ", attachments: [] }));
    } else {
      fireEvent.click(screen.getByRole("button", { name: "Choose how to deliver the message" }));
      fireEvent.click(screen.getByRole("menuitem", { name: /Queue/ }));
      await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), {
        type: "queue", expectedTurnId: "turn-1",
      }));
      expect(ipc.draftsSave).toHaveBeenLastCalledWith(sessionTarget("thread-1"), { text: text + " ", attachments: [] });
    }
  });

  it("does not select a mention when Enter has Shift or scheduling modifiers", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "src/main.ts",
        absolutePath: "/repo/src/main.ts",
        fileName: "main.ts",
        root: "/repo",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const props = baseProps({
      snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }),
    });
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    renderWithProviders(<Composer {...props} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@src" } });
    expect(await screen.findByRole("button", { name: /src\/main\.ts/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(input).toHaveValue("@src");
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "steer", expectedTurnId: "turn-1" }));
  });

  it("quotes relative mention paths in independent conversations", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "docs/My File.md",
        absolutePath: "/repo/docs/My File.md",
        fileName: "My File.md",
        root: "/repo",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    const props = baseProps({ snapshot: makeSnapshot({ projectId: null, directoryId: 1 }) });
    renderWithProviders(<Composer {...props} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@doc" } });
    expect(await screen.findByRole("button", { name: /My File\.md/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(input).toHaveValue('@"docs/My File.md" '));
  });

  it("preserves new text typed while an earlier send is pending", async () => {
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => { finish = resolve; });
    const ipc = createMockIpc();
    vi.mocked(ipc.threadSubmitDraft).mockReturnValueOnce(pending.then(() => ({ type: "turnStarted", turnId: "turn-1" })));
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledWith("thread-1", expect.any(Number), { type: "send" }));

    fireEvent.change(input, { target: { value: "new unsent text" } });
    expect(input).toHaveValue("new unsent text");
    await act(async () => finish());
    expect(input).toHaveValue("new unsent text");
  });

  it("blocks /compact on Ctrl+Enter during an active turn", async () => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "  /compact  " } });
    await act(async () => {
      fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    });
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
    expect(input).toHaveValue("  /compact  ");
  });

  it("saves edits from a first send even when navigation unmounts the draft", async () => {
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => { finish = resolve; });
    const ipc = createMockIpc({ threadStart: vi.fn(async () => { await pending; return makeSnapshot(); }) });
    const view = renderWithProviders(<Composer {...baseProps({ snapshot: null })} />, { ipc });
    const input = screen.getByRole("textbox");
    fireEvent.click(screen.getByRole("button", { name: /Approval/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Full access" }));
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [], options: expect.objectContaining({ approvalPreset: "fullAccess" }) }, expect.any(Number)));
    fireEvent.change(input, { target: { value: "next draft" } });
    view.unmount();
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "next draft", attachments: [] }));
    await act(async () => finish());
    expect(ipc.draftsSave).toHaveBeenCalledTimes(2);
    expect(ipc.draftsClear).not.toHaveBeenCalled();
  });

  it.each(["Queue", "Steer"])("blocks /compact in the %s menu action", (label) => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox");
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.click(screen.getByRole("button", { name: "Choose how to deliver the message" }));
    fireEvent.click(screen.getByRole("menuitem", { name: new RegExp(label) }));
    expect(input).toHaveValue("/compact");
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  });

  it("offers a manual copy of uncertain work without overwriting input or sending it", () => {
    const props = baseProps({
      snapshot: makeSnapshot({
        queue: [{
          id: 1, threadId: "thread-1", text: "check history first",
          attachments: [], createdAt: 1, orderIndex: 0, deliveryUncertain: true,
        }],
      }),
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox");
    const copy = screen.getByRole("button", { name: "Delivery unknown" });
    fireEvent.change(input, { target: { value: "keep me" } });
    expect(copy).toBeDisabled();
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.click(copy);
    expect(input).toHaveValue("check history first");
    expect(ipc.threadQueueRemove).not.toHaveBeenCalled();
    expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  });
});

describe("independent first-turn recovery", () => {
  beforeEach(() => {
    useThreadStore.getState().reset();
    useAppStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  });

  it.each([false, true])("displays the session preset unless App default is explicitly selected (reset %s)", async (reset) => {
    const input = {
      text: "retry", attachments: [], submissionId: crypto.randomUUID(),
      options: { model: null, thinking: null, approvalPreset: reset ? "fullAccess" as const : null, planMode: false },
    };
    const props = baseProps({
      target: independentTarget, snapshot: null, defaultApprovalPreset: "readOnly",
      draft: {
        target: independentTarget, revision: 1, input, updatedAt: 1,
        recovery: { phase: "created", threadId: "solo", sessionApprovalPreset: "fullAccess", canRetry: true },
      },
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const control = screen.getByRole("button", { name: "Approval, Full access" });
    if (reset) {
      fireEvent.click(control);
      fireEvent.click(screen.getByRole("menuitemradio", { name: "App default" }));
      expect(screen.getByRole("button", { name: "Approval, Read only" })).toBeEnabled();
    }
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(independentTarget, {
      ...input, options: { ...input.options, ...(reset ? { approvalPreset: "appDefault" } : {}) },
    }, expect.any(Number)));
  });

  it("does not replay an applied App default reset after a rejection", async () => {
    const input = {
      text: "retry", attachments: [], submissionId: crypto.randomUUID(),
      options: { model: null, thinking: null, approvalPreset: null, planMode: false },
    };
    const draft = {
      target: independentTarget, revision: 1, updatedAt: 1, input,
      recovery: { phase: "created" as const, threadId: "solo", sessionApprovalPreset: "readOnly" as const, canRetry: true },
    };
    const props = baseProps({
      target: independentTarget, snapshot: null, defaultApprovalPreset: "readOnly",
      draft: { ...draft, recovery: { ...draft.recovery, sessionApprovalPreset: "fullAccess" } },
    });
    const ipc = createMockIpc({ draftsGet: async () => draft });
    vi.mocked(ipc.threadStart).mockRejectedValueOnce(new Error("Rejected by Codex"));
    const { rerender } = renderWithProviders(<Composer {...props} />, { ipc });
    fireEvent.click(screen.getByRole("button", { name: "Approval, Full access" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "App default" }));
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText("Rejected by Codex")).toBeInTheDocument();
    expect(ipc.threadStart).toHaveBeenLastCalledWith(independentTarget, {
      ...input, options: { ...input.options, approvalPreset: "appDefault" },
    }, expect.any(Number));
    rerender(<Composer {...props} draft={draft} defaultApprovalPreset="fullAccess" />);
    expect(screen.getByRole("button", { name: "Approval, Read only" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledTimes(2));
    expect(ipc.threadStart).toHaveBeenLastCalledWith(independentTarget, input, expect.any(Number));
    expect(ipc.draftsSave).toHaveBeenCalledTimes(1);
  });

  it("blocks both Enter and the send button when the server cannot confirm delivery", () => {
    const props = baseProps({
      target: independentTarget, snapshot: null,
      draft: {
        target: independentTarget, revision: 1, updatedAt: 1,
        input: { text: "pending", attachments: [], submissionId: crypto.randomUUID() },
        recovery: { phase: "uncertain", threadId: "solo", sessionApprovalPreset: "readOnly", canRetry: false },
      },
    });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "Enter" });
    expect(ipc.threadStart).not.toHaveBeenCalled();
  });

  it("distinguishes same-named files across roots and inserts the chosen absolute path", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "src/main.ts",
        absolutePath: "/repo/one/src/main.ts",
        fileName: "main.ts",
        root: "/repo/one",
        matchType: "file",
        score: 1,
        indices: null,
      },
      {
        path: "src/main.ts",
        absolutePath: "/repo/two/src/main.ts",
        fileName: "main.ts",
        root: "/repo/two",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    renderWithProviders(<Composer {...baseProps({ multiRoot: true })} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@main" } });
    const rows = await screen.findAllByRole("button", { name: /src\/main\.ts/ });
    expect(rows).toHaveLength(2);
    expect(screen.getByText("/repo/one")).toBeVisible();
    expect(screen.getByText("/repo/two")).toBeVisible();
    fireEvent.click(rows[1]);
    await waitFor(() => expect(input).toHaveValue("@/repo/two/src/main.ts "));
  });

  it("quotes multi-root paths with spaces and quotes", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: 'notes/"quoted" file.md',
        absolutePath: '/work/a b/notes/"quoted" file.md',
        fileName: '"quoted" file.md',
        root: "/work/a b",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    renderWithProviders(<Composer {...baseProps({ multiRoot: true })} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@file" } });
    fireEvent.click(await screen.findByRole("button", { name: /quoted/ }));
    await waitFor(() =>
      expect(input).toHaveValue('@"/work/a b/notes/\\"quoted\\" file.md" '),
    );
  });

  it("formats cross-drive Windows paths as unambiguous quoted references", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "src\\main.ts",
        absolutePath: "C:\\work\\my repo\\src\\main.ts",
        fileName: "main.ts",
        root: "C:\\work\\my repo",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    renderWithProviders(<Composer {...baseProps({ multiRoot: true })} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@main" } });
    expect(await screen.findByText("C:\\work\\my repo")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /main\.ts/ }));
    await waitFor(() => expect(input).toHaveValue('@"C:\\work\\my repo\\src\\main.ts" '));
  });

  it("clears stale mentions and ignores older results after the folder revision changes", async () => {
    let resolveOld!: (files: FileSearchResult[]) => void;
    let resolveNew!: (files: FileSearchResult[]) => void;
    const oldSearch = new Promise<FileSearchResult[]>((resolve) => { resolveOld = resolve; });
    const newSearch = new Promise<FileSearchResult[]>((resolve) => { resolveNew = resolve; });
    const onSearchFiles = vi.fn<RelayIpc["filesSearch"]>()
      .mockReturnValueOnce(oldSearch)
      .mockReturnValueOnce(newSearch);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    const props = baseProps({ multiRoot: true, folderRevision: 1 });
    const view = renderWithProviders(<Composer {...props} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@same" } });
    await waitFor(() => expect(onSearchFiles).toHaveBeenCalledTimes(1));
    view.rerender(<Composer {...props} folderRevision={2} />);
    await waitFor(() => expect(onSearchFiles).toHaveBeenCalledTimes(2));
    await act(async () => {
      resolveOld([{
        path: "same.md",
        absolutePath: "/repo/old/same.md",
        fileName: "same.md",
        root: "/repo/old",
        matchType: "file",
        score: 1,
        indices: null,
      }]);
    });
    expect(screen.queryByText("same.md")).toBeNull();
    await act(async () => {
      resolveNew([{
        path: "same.md",
        absolutePath: "/repo/new/same.md",
        fileName: "same.md",
        root: "/repo/new",
        matchType: "file",
        score: 1,
        indices: null,
      }]);
    });
    expect(await screen.findByText("/repo/new")).toBeVisible();
  });

  it("applies newly read Codex defaults to a draft with no explicit selection", async () => {
    const baseModel = sampleModels[0];
    const models = [
      { ...baseModel, id: "model-a", model: "model-a", displayName: "Model A", defaultReasoningEffort: "low", isDefault: true },
      { ...baseModel, id: "model-b", model: "model-b", displayName: "Model B", defaultReasoningEffort: "high", isDefault: false },
    ];
    const props = baseProps({
      snapshot: null,
      target: projectTarget(1),
      models,
      defaults: { model: "model-a", thinking: "low", approvalPreset: "readOnly" },
    });
    const view = renderWithProviders(<Composer {...props} />);
    expect(await screen.findByRole("button", { name: "Model, Model A" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, Low" })).toBeEnabled();
    view.rerender(<Composer {...props} defaults={{ model: "model-b", thinking: "high", approvalPreset: "fullAccess" }} />);
    expect(await screen.findByRole("button", { name: "Model, Model B" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Thinking level, High" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Approval, Full access · Codex default" })).toBeEnabled();
  });
});
