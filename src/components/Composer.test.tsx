import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "../stores/appStore";
import { makeSnapshot, sampleModes, sampleModels, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Composer, type ComposerProps } from "./Composer";

function baseProps(overrides: Partial<ComposerProps> = {}): ComposerProps {
  return {
    projectId: 1,
    snapshot: makeSnapshot(),
    models: sampleModels,
    collaborationModes: sampleModes,
    onSend: vi.fn(async () => undefined),
    onSteer: vi.fn(async () => undefined),
    onQueue: vi.fn(async () => undefined),
    onRemoveQueue: vi.fn(async () => undefined),
    onCompact: vi.fn(async () => undefined),
    onSetOptions: vi.fn(async () => undefined),
    onSetGoal: vi.fn(async () => undefined),
    onClearGoal: vi.fn(async () => undefined),
    onStop: vi.fn(async () => undefined),
    onStartThread: vi.fn(async () => undefined),
    onSaveDraft: vi.fn(async () => undefined),
    onClearDraft: vi.fn(async () => undefined),
    onSearchFiles: vi.fn(async () => []),
    onPickImage: vi.fn(async () => null),
    onSaveImage: vi.fn(async () => ({
      id: "img-1",
      path: "/tmp/pasted.png",
      name: "pasted.png",
      mimeType: "image/png",
    })),
    ...overrides,
  };
}

describe("Composer", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  });

  it("sends on Enter while idle and respects Shift+Enter and IME composition", async () => {
    const props = baseProps();
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });

    fireEvent.change(input, { target: { value: "  hello world  " } });
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(props.onSend).not.toHaveBeenCalled();

    fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
    expect(props.onSend).not.toHaveBeenCalled();

    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(props.onSend).toHaveBeenCalledWith("hello world", []));
    expect(input).toHaveValue("");
  });

  it("lets the runtime route Enter and steers with Ctrl+Enter while a turn is running", async () => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });

    fireEvent.change(input, { target: { value: "follow up" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(props.onSend).toHaveBeenCalledWith("follow up", []));
    expect(props.onQueue).not.toHaveBeenCalled();
    await waitFor(() => expect(input).toHaveValue(""));

    fireEvent.change(input, { target: { value: "change course" } });
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() => expect(props.onSteer).toHaveBeenCalledWith("change course", [], "turn-1"));
    expect(props.onQueue).not.toHaveBeenCalled();
  });

  it("exposes a keyboard-accessible delivery menu only during a turn", async () => {
    const props = baseProps();
    const view = renderWithProviders(<Composer {...props} />);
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
    await waitFor(() => expect(props.onSteer).toHaveBeenCalledWith("adjust", [], "turn-1"));
    expect(props.onQueue).not.toHaveBeenCalled();
  });

  it("intercepts exact /compact while idle, running and in a draft", async () => {
    const idle = baseProps();
    const view = renderWithProviders(<Composer {...idle} />);
    let input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "  /compact  " } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(idle.onCompact).toHaveBeenCalledTimes(1));
    expect(idle.onSend).not.toHaveBeenCalled();

    const running = baseProps({
      snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }),
    });
    view.rerender(<Composer {...running} />);
    input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Wait for the current turn to finish before running /compact.")).toBeInTheDocument();
    expect(running.onQueue).not.toHaveBeenCalled();
    expect(running.onCompact).not.toHaveBeenCalled();

    const draft = baseProps({ snapshot: null });
    view.rerender(<Composer {...draft} />);
    input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(await screen.findByText("Start the thread before running /compact.")).toBeInTheDocument();
    expect(draft.onStartThread).not.toHaveBeenCalled();
  });

  it("does not treat /compact with attachments as the compact command", async () => {
    const props = baseProps({ onPickImage: vi.fn(async () => "/tmp/picture.png") });
    renderWithProviders(<Composer {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Add image" }));
    expect(await screen.findByText("picture.png")).toBeInTheDocument();
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() =>
      expect(props.onSend).toHaveBeenCalledWith("/compact", [
        expect.objectContaining({ path: "/tmp/picture.png" }),
      ]),
    );
    expect(props.onCompact).not.toHaveBeenCalled();
  });

  it("starts a new thread from a draft and restores saved draft text", async () => {
    const props = baseProps({
      snapshot: null,
      draft: { projectId: 1, text: "saved draft", attachments: [], updatedAt: 1 },
    });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    expect(input).toHaveValue("saved draft");
    fireEvent.change(input, { target: { value: "first message" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(props.onStartThread).toHaveBeenCalledWith("first message", []));
  });

  it("flushes the latest draft when the composer unmounts", async () => {
    const onSaveDraft = vi.fn(async () => undefined);
    const view = renderWithProviders(
      <Composer {...baseProps({ snapshot: null, onSaveDraft })} />,
    );
    fireEvent.change(screen.getByRole("textbox", { name: "Message Codex…" }), {
      target: { value: "unsent draft" },
    });
    view.unmount();
    await waitFor(() => expect(onSaveDraft).toHaveBeenCalledWith("unsent draft", []));
  });

  it("does not restore a draft after the first thread start succeeds and unmounts", async () => {
    const onSaveDraft = vi.fn(async () => undefined);
    let unmountNow: (() => void) | null = null;
    const onStartThread = vi.fn(async () => {
      unmountNow?.();
    });
    const view = renderWithProviders(
      <Composer {...baseProps({ snapshot: null, onStartThread, onSaveDraft })} />,
    );
    unmountNow = view.unmount;
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "first message" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(onStartThread).toHaveBeenCalledWith("first message", []));
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(onSaveDraft).not.toHaveBeenCalled();
  });

  it("keeps and persists the draft when starting a thread fails", async () => {
    const onStartThread = vi.fn(async () => {
      throw new Error("start failed");
    });
    const onSaveDraft = vi.fn(async () => undefined);
    renderWithProviders(
      <Composer {...baseProps({ snapshot: null, onStartThread, onSaveDraft })} />,
    );
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "keep me" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(onSaveDraft).toHaveBeenCalledWith("keep me", []));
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
    renderWithProviders(<Composer {...props} />);

    fireEvent.click(screen.getByRole("button", { name: "Remove queued message" }));
    await waitFor(() => expect(props.onRemoveQueue).toHaveBeenCalledWith(7));

    fireEvent.click(screen.getByRole("button", { name: "Plan mode" }));
    await waitFor(() =>
      expect(props.onSetOptions).toHaveBeenCalledWith({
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
      expect(props.onSetOptions).toHaveBeenLastCalledWith({
        model: "gpt-5.2",
        thinking: null,
        approvalPreset: "readOnly",
        planMode: false,
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: /Approval/ }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "Workspace write" }));
    await waitFor(() =>
      expect(props.onSetOptions).toHaveBeenLastCalledWith({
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
    renderWithProviders(<Composer {...props} />);
    const trigger = screen.getByRole("button", { name: "Thinking level, Medium" });
    trigger.focus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("menuitemradio", { name: "Medium", checked: true })).toHaveFocus();
    await user.keyboard("{ArrowDown}{Escape}");
    expect(props.onSetOptions).not.toHaveBeenCalled();
    expect(trigger).toHaveFocus();
    await user.keyboard("{Enter}{End}{Enter}");
    expect(props.onSetOptions).toHaveBeenCalledWith({ ...options, thinking: "high" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(trigger).toHaveFocus();
    await user.keyboard("{Enter}{Home}{Enter}");
    expect(props.onSetOptions).toHaveBeenLastCalledWith({ ...options, thinking: null });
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
    renderWithProviders(<Composer {...props} />);
    const trigger = screen.getByRole("button", { name: "Thinking level, Ultra" });
    await user.click(trigger);
    expect(screen.getAllByRole("menuitemradio").map((item) => item.textContent)).toEqual([
      "Codex default", "Low", "Medium", "High", "Extra high", "Max", "Ultra", "Persistent", "future-mode",
    ]);
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("Ultra");
    const persistent = screen.getByRole("menuitemradio", { name: "Persistent" });
    expect(persistent).toHaveAttribute("title", "About persistent");
    await user.click(persistent);
    expect(props.onSetOptions).toHaveBeenLastCalledWith({ ...options, thinking: "persistent" });
    await user.click(trigger);
    await user.click(screen.getByRole("menuitemradio", { name: "future-mode" }));
    expect(props.onSetOptions).toHaveBeenLastCalledWith({ ...options, thinking: "future-mode" });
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

  it("matches model aliases, keeps unlisted levels, and clears unsupported levels on a model change", async () => {
    const user = userEvent.setup();
    const options = { ...makeSnapshot().options, model: "alias", thinking: "custom" };
    const props = baseProps({
      snapshot: makeSnapshot({ options }),
      models: [
        { ...sampleModels[0], model: "alias" },
        { ...sampleModels[0], id: "hidden", model: "hidden", displayName: "Hidden", hidden: true },
        { ...sampleModels[0], id: "other", model: "other", displayName: "Other" },
      ],
    });
    renderWithProviders(<Composer {...props} />);
    await user.click(screen.getByRole("button", { name: /Thinking level/ }));
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("custom");
    await user.click(screen.getByRole("button", { name: "Model, GPT-5.2" }));
    expect(screen.queryByRole("menu", { name: "Thinking level" })).toBeNull();
    expect(screen.queryByText("Hidden")).toBeNull();
    await user.click(screen.getByRole("menuitemradio", { name: "GPT-5.2", checked: true }));
    expect(props.onSetOptions).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: /Model/ }));
    await user.click(screen.getByRole("menuitemradio", { name: "Other" }));
    expect(props.onSetOptions).toHaveBeenCalledWith({ ...options, model: "other", thinking: null });
  });

  it("locates models by name without changing the selection until confirmed", async () => {
    const user = userEvent.setup();
    const props = baseProps({
      models: [
        ...sampleModels,
        { ...sampleModels[0], id: "other", model: "other", displayName: "GPT-5.3" },
      ],
    });
    renderWithProviders(<Composer {...props} />);
    await user.click(screen.getByRole("button", { name: /Model/ }));
    await user.keyboard("gpt-5.3");
    expect(screen.getByRole("menuitemradio", { name: "GPT-5.3" })).toHaveFocus();
    expect(screen.getByRole("menuitemradio", { checked: true })).toHaveTextContent("Codex default");
    expect(props.onSetOptions).not.toHaveBeenCalled();
    await user.keyboard("{Enter}");
    expect(props.onSetOptions).toHaveBeenCalledWith(expect.objectContaining({ model: "other" }));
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
    const props = baseProps({ onPickImage: vi.fn(async () => "/tmp/picture.png") });
    renderWithProviders(<Composer {...props} />);
    fireEvent.click(screen.getByRole("button", { name: "Add image" }));
    expect(await screen.findByText("picture.png")).toBeInTheDocument();
    fireEvent.change(screen.getByRole("textbox", { name: "Message Codex…" }), {
      target: { value: "describe this" },
    });
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Message Codex…" }), {
      key: "Enter",
    });
    await waitFor(() =>
      expect(props.onSend).toHaveBeenCalledWith("describe this", [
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
    const props = baseProps({ onSearchFiles });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@src" } });
    expect(await screen.findByRole("button", { name: /src\/main\.ts/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(input).toHaveValue("@src/main.ts "));
    expect(props.onSend).not.toHaveBeenCalled();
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
      onSearchFiles,
    });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@src" } });
    expect(await screen.findByRole("button", { name: /src\/main\.ts/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
    expect(input).toHaveValue("@src");
    expect(props.onSteer).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    await waitFor(() => expect(props.onSteer).toHaveBeenCalledWith("@src", [], "turn-1"));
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
    const props = baseProps({ onSearchFiles });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "@doc" } });
    expect(await screen.findByRole("button", { name: /My File\.md/ })).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(input).toHaveValue('@"docs/My File.md" '));
  });

  it("preserves new text typed while an earlier send is pending", async () => {
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => { finish = resolve; });
    const onSend = vi.fn(() => pending);
    renderWithProviders(<Composer {...baseProps({ onSend })} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onSend).toHaveBeenCalledWith("first", []);

    fireEvent.change(input, { target: { value: "new unsent text" } });
    expect(input).toHaveValue("new unsent text");
    await act(async () => finish());
    expect(input).toHaveValue("new unsent text");
  });

  it("blocks /compact on Ctrl+Enter during an active turn", async () => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox", { name: "Message Codex…" });
    fireEvent.change(input, { target: { value: "  /compact  " } });
    await act(async () => {
      fireEvent.keyDown(input, { key: "Enter", ctrlKey: true });
    });
    expect(props.onSteer).not.toHaveBeenCalled();
    expect(props.onQueue).not.toHaveBeenCalled();
    expect(props.onCompact).not.toHaveBeenCalled();
    expect(input).toHaveValue("  /compact  ");
  });

  it("saves edits from a first send even when navigation unmounts the draft", async () => {
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => { finish = resolve; });
    const props = baseProps({ snapshot: null, onStartThread: vi.fn(() => pending) });
    const view = renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox");
    fireEvent.change(input, { target: { value: "first" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(props.onStartThread).toHaveBeenCalledWith("first", []));
    fireEvent.change(input, { target: { value: "next draft" } });
    view.unmount();
    await waitFor(() => expect(props.onSaveDraft).toHaveBeenCalledWith("next draft", []));
    await act(async () => finish());
    expect(props.onSaveDraft).toHaveBeenCalledTimes(1);
    expect(props.onClearDraft).not.toHaveBeenCalled();
  });

  it.each(["Queue", "Steer"])("blocks /compact in the %s menu action", (label) => {
    const props = baseProps({ snapshot: makeSnapshot({ status: "running", activeTurnId: "turn-1" }) });
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox");
    fireEvent.change(input, { target: { value: "/compact" } });
    fireEvent.click(screen.getByRole("button", { name: "Choose how to deliver the message" }));
    fireEvent.click(screen.getByRole("menuitem", { name: new RegExp(label) }));
    expect(input).toHaveValue("/compact");
    expect(props.onQueue).not.toHaveBeenCalled();
    expect(props.onSteer).not.toHaveBeenCalled();
    expect(props.onCompact).not.toHaveBeenCalled();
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
    renderWithProviders(<Composer {...props} />);
    const input = screen.getByRole("textbox");
    const copy = screen.getByRole("button", { name: "Delivery unknown" });
    fireEvent.change(input, { target: { value: "keep me" } });
    expect(copy).toBeDisabled();
    fireEvent.change(input, { target: { value: "" } });
    fireEvent.click(copy);
    expect(input).toHaveValue("check history first");
    expect(props.onRemoveQueue).not.toHaveBeenCalled();
    expect(props.onSend).not.toHaveBeenCalled();
  });
});
