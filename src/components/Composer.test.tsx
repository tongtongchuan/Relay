import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { independentTarget, projectTarget, sessionTarget } from "../lib/conversations";
import { useThreadStore } from "../stores/threadStore";
import { useAppStore } from "../stores/appStore";
import { createMockIpc, makeSnapshot, sampleModes, sampleModels, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Composer, type ComposerProps } from "./Composer";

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
    expect(ipc.threadSend).not.toHaveBeenCalled();

    fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
    expect(ipc.threadSend).not.toHaveBeenCalled();

    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSend).toHaveBeenCalledWith("thread-1", "hello world", []));
    expect(input).toHaveValue("");
  });

  it("lets the runtime route Enter and steers with Ctrl+Enter while a turn is running", async () => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    const { ipc } = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });

    fireEvent.change(input, { target: { value: "follow up" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadSend).toHaveBeenCalledWith("thread-1", "follow up", []));
    expect(ipc.threadQueueAdd).not.toHaveBeenCalled();
    await waitFor(() => expect(input).toHaveValue(""));

    fireEvent.change(input, { target: { value: "change course" } });
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() => expect(ipc.threadSteer).toHaveBeenCalledWith("thread-1", "change course", [], "turn-1"));
    expect(ipc.threadQueueAdd).not.toHaveBeenCalled();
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
    await waitFor(() => expect(ipc.threadSteer).toHaveBeenCalledWith("thread-1", "adjust", [], "turn-1"));
    expect(ipc.threadQueueAdd).not.toHaveBeenCalled();
  });

  it("intercepts exact /compact while idle, running and in a draft", async () => {
    const idle = baseProps();
    const view = renderWithProviders(<Composer {...idle} />);
    const { ipc } = view;
    let input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "  /compact  " } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadCompact).toHaveBeenCalledTimes(1));
    expect(ipc.threadSend).not.toHaveBeenCalled();

    const running = baseProps({
      snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }),
    });
    view.rerender(<Composer {...running} />);
    input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Wait for the current turn to finish before running /compact.")).toBeInTheDocument();
    expect(ipc.threadQueueAdd).not.toHaveBeenCalled();
    expect(ipc.threadCompact).toHaveBeenCalledTimes(1);

    const draft = baseProps({ snapshot: null });
    view.rerender(<Composer {...draft} />);
    input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Start the thread before running /compact.")).toBeInTheDocument();
    expect(ipc.threadStart).not.toHaveBeenCalled();
  });

  it("does not treat /compact with attachments as the compact command", async () => {
    const ipc = createMockIpc({ dialogPickImage: vi.fn(async () => "/tmp/picture.png") });
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
    fireEvent.click(screen.getByRole("button", { name: "Add image" }));
    expect(await screen.findByText("picture.png")).toBeInTheDocument();
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(ipc.threadSend).toHaveBeenCalledWith("thread-1", "/compact", [
        expect.objectContaining({ path: "/tmp/picture.png" }),
      ]),
    );
    expect(ipc.threadCompact).not.toHaveBeenCalled();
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
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first message", attachments: [] }));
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
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [] }));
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
    } }));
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
    }));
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
    fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
    fireEvent.blur(window);
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    expect(ipc.threadSetOptions).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    fireEvent.change(input, { target: { value: "  first  " } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledExactlyOnceWith(projectTarget(1), { text: "first", attachments: [], options: {
      model: "gpt-5.2", thinking: "high", approvalPreset: "workspaceWrite", planMode: true,
    } }));
    await waitFor(() => expect(input).toHaveValue(""));
    expect(screen.getByRole("button", { name: "Plan mode" })).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByRole("button", { name: "Approval, Codex default" })).toBeEnabled();
  });

  it("keeps empty-editor selections local and discards them on unmount", () => {
    const props = baseProps({ snapshot: null });
    const { ipc, unmount } = renderWithProviders(<Composer {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
    expect(screen.getByRole("button", { name: "Plan mode" })).toHaveAttribute("aria-pressed", "true");
    unmount();
    renderWithProviders(<Composer {...props} />, { ipc });
    expect(screen.getByRole("button", { name: "Plan mode" })).toHaveAttribute("aria-pressed", "false");
    expect(ipc.draftsSave).not.toHaveBeenCalled();
    expect(ipc.draftsClear).not.toHaveBeenCalled();
  });

  it("restores the options and resets them only when the last content is removed", async () => {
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
    expect(screen.getByRole("button", { name: "Plan mode" })).toHaveAttribute("aria-pressed", "false");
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
    fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
    expect(screen.getByRole("button", { name: "Plan mode" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "saved", attachments: [], options: { ...options, planMode: false } }));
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
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first message", attachments: [] }));
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(ipc.draftsSave).not.toHaveBeenCalled();
  });

  it("keeps and persists the draft when starting a thread fails", async () => {
    const threadStart = vi.fn(async () => {
      throw new Error("start failed");
    });
    const ipc = createMockIpc({ threadStart });
    renderWithProviders(<Composer {...baseProps({ snapshot: null })} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "keep me" } });
    fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "keep me", attachments: [], options: {
      model: null, thinking: null, approvalPreset: null, planMode: true,
    } }));
    expect(input).toHaveValue("keep me");
  });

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

    fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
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
    const plan = screen.getByRole("button", { name: "Plan mode" });
    expect(plan).toBeDisabled();
    expect(plan).toHaveAttribute(
      "title",
      "Plan mode is not available in this Codex installation",
    );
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
    expect(screen.getByRole("button", { name: "Plan mode" })).toBeEnabled();
  });

  it("adds picked images to attachments and sends them", async () => {
    const ipc = createMockIpc({ dialogPickImage: vi.fn(async () => "/tmp/picture.png") });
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
      expect(ipc.threadSend).toHaveBeenCalledWith("thread-1", "describe this", [
        expect.objectContaining({ path: "/tmp/picture.png", name: "picture.png" }),
      ]),
    );
  });

  it("searches @ file references and inserts the selected path without sending", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "src/main.ts",
        fileName: "main.ts",
        root: "/repo",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@src" } });
    expect(await screen.findByRole("button", { name: /src\/main\.ts/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(input).toHaveValue("@src/main.ts "));
    expect(onSearchFiles).toHaveBeenCalledWith(sessionTarget("thread-1"), "src");
    expect(ipc.threadSend).not.toHaveBeenCalled();
  });

  it("does not select a mention when Enter has Shift or scheduling modifiers", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "src/main.ts",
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
    expect(ipc.threadSteer).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() => expect(ipc.threadSteer).toHaveBeenCalledWith("thread-1", "@src", [], "turn-1"));
  });

  it("quotes mention paths that contain whitespace", async () => {
    const onSearchFiles = vi.fn(async () => [
      {
        path: "docs/My File.md",
        fileName: "My File.md",
        root: "/repo",
        matchType: "file",
        score: 1,
        indices: null,
      },
    ]);
    const ipc = createMockIpc({ filesSearch: onSearchFiles });
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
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
    vi.mocked(ipc.threadSend).mockReturnValueOnce(pending.then(() => ({ type: "turnStarted", turnId: "turn-1" })));
    renderWithProviders(<Composer {...baseProps()} />, { ipc });
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(ipc.threadSend).toHaveBeenCalledWith("thread-1", "first", []);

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
    expect(ipc.threadSteer).not.toHaveBeenCalled();
    expect(ipc.threadQueueAdd).not.toHaveBeenCalled();
    expect(ipc.threadCompact).not.toHaveBeenCalled();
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
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledWith(projectTarget(1), { text: "first", attachments: [], options: expect.objectContaining({ approvalPreset: "fullAccess" }) }));
    fireEvent.change(input, { target: { value: "next draft" } });
    view.unmount();
    await waitFor(() => expect(ipc.draftsSave).toHaveBeenCalledWith(projectTarget(1), { text: "next draft", attachments: [] }));
    await act(async () => finish());
    expect(ipc.draftsSave).toHaveBeenCalledTimes(1);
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
    expect(ipc.threadQueueAdd).not.toHaveBeenCalled();
    expect(ipc.threadSteer).not.toHaveBeenCalled();
    expect(ipc.threadCompact).not.toHaveBeenCalled();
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
    expect(ipc.threadSend).not.toHaveBeenCalled();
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
    }));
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
    });
    rerender(<Composer {...props} draft={draft} defaultApprovalPreset="fullAccess" />);
    expect(screen.getByRole("button", { name: "Approval, Read only" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(ipc.threadStart).toHaveBeenCalledTimes(2));
    expect(ipc.threadStart).toHaveBeenLastCalledWith(independentTarget, input);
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
});
