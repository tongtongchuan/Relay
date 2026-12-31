import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "../stores/appStore";
import type { PendingRequest, PendingResponse, ThreadSnapshot, TimelineItem } from "../lib/ipc";
import { makeSnapshot, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Timeline } from "./Timeline";

function snapshotWith(overrides: Partial<ThreadSnapshot>): ThreadSnapshot {
  return makeSnapshot({ seq: 4, ...overrides });
}

const timelineItems: TimelineItem[] = [
  {
    id: "u1",
    turnId: "t1",
    createdAt: 1,
    kind: { type: "userMessage", text: "Please fix this", attachments: [] },
  },
  {
    id: "a1",
    turnId: "t1",
    createdAt: 2,
    kind: { type: "assistantMessage", text: "Here is a patch:\n```ts\nconst x = 1;\n```" },
  },
  {
    id: "r1",
    turnId: "t1",
    createdAt: 3,
    kind: { type: "reasoning", summary: "I looked", content: "Detailed chain" },
  },
  {
    id: "c1",
    turnId: "t1",
    createdAt: 4,
    kind: {
      type: "commandExecution",
      command: "cargo test",
      cwd: "/repo",
      status: "completed",
      output: "tests passed",
      exitCode: 0,
      durationMs: 1200,
    },
  },
  {
    id: "f1",
    turnId: "t1",
    createdAt: 5,
    kind: {
      type: "fileChange",
      status: "completed",
      files: [{ path: "src/main.rs", kind: "update", diff: "@@ -1 +1 @@\n-old\n+new" }],
    },
  },
  {
    id: "m1",
    turnId: "t1",
    createdAt: 6,
    kind: {
      type: "mcpToolCall",
      server: "github",
      tool: "search",
      argumentsJson: '{"q":"relay"}',
      status: "completed",
      resultJson: '{"count":1}',
      error: null,
    },
  },
  {
    id: "s1",
    turnId: "t1",
    createdAt: 7,
    kind: {
      type: "subAgentActivity",
      childThreadId: "child-1",
      tool: "spawnAgent",
      status: "completed",
      prompt: "Inspect the tests",
      model: "gpt-5.2",
      reasoningEffort: "low",
      agents: [],
    },
  },
  { id: "k1", turnId: "t1", createdAt: 8, kind: { type: "contextCompaction" } },
];

describe("Timeline", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  });

  it("keeps the user label off screen and the reply header free of avatars", () => {
    renderWithProviders(<Timeline snapshot={snapshotWith({ items: timelineItems.slice(0, 2) })} />);
    expect(screen.queryByText("You")).not.toBeInTheDocument();
    expect(screen.getByRole("article", { name: "User message" })).toHaveTextContent("Please fix this");
    const speaker = screen.getByText("Codex");
    expect(speaker).toBeVisible();
    expect(speaker.parentElement?.querySelector("img, svg")).toBeNull();
  });

  it("formats messages and plans but copies the original assistant Markdown", async () => {
    const user = userEvent.setup();
    const response = "## Result\n\n**Done**";
    const snapshot = snapshotWith({
      items: [
        { ...timelineItems[0], kind: { type: "userMessage", text: "Review **this**", attachments: [] } },
        { id: "plan", turnId: "t1", createdAt: 2, kind: { type: "plan", text: "- [x] Review" } },
        { ...timelineItems[1], kind: { type: "assistantMessage", text: response } },
      ],
    });
    renderWithProviders(<Timeline snapshot={snapshot} />);
    expect(screen.getByRole("article", { name: "User message" }).querySelector("strong")).toHaveTextContent("this");
    expect(screen.getByRole("checkbox")).toBeChecked();
    expect(screen.getByRole("heading", { name: "Result" })).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Copy response" }));
    expect(await navigator.clipboard.readText()).toBe(response);
  });

  it("renders messages and collapsible tool cards with safe code blocks", () => {
    const onOpenSubagent = vi.fn();
    renderWithProviders(
      <Timeline
        snapshot={snapshotWith({ items: timelineItems })}
        onOpenSubagent={onOpenSubagent}
      />,
    );

    expect(screen.getByText("Please fix this")).toBeInTheDocument();
    expect(screen.getByText("const x = 1;")).toBeInTheDocument();
    expect(screen.getByText("Context compacted")).toBeInTheDocument();
    expect(screen.getByText("github / search")).toBeInTheDocument();

    expect(screen.queryByText("Detailed chain")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Reasoning/ }));
    expect(screen.getByText("Detailed chain")).toBeInTheDocument();

    expect(screen.queryByText("tests passed")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Command/ }));
    expect(screen.getByText("tests passed")).toBeInTheDocument();
    expect(screen.getByText("/repo")).toBeInTheDocument();
    expect(screen.getByText("Exit 0")).toBeInTheDocument();

    expect(screen.queryByText("src/main.rs")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /File changes/ }));
    expect(screen.getByText("src/main.rs")).toBeInTheDocument();
    expect(screen.getByText(/\+new/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Open subagent" }));
    expect(onOpenSubagent).toHaveBeenCalledWith("child-1");
  });

  it("summarizes multi-file edits and expands only the requested file", () => {
    const snapshot = snapshotWith({
      items: [{
        id: "patch",
        turnId: "t1",
        createdAt: 100,
        kind: {
          type: "fileChange",
          files: [
            { path: "one.ts", kind: "update", diff: "-one\n+first" },
            { path: "two.ts", kind: "add", diff: "+second" },
          ],
          status: "completed",
        },
      }],
    });
    renderWithProviders(<Timeline snapshot={snapshot} />);
    expect(screen.getByText("+2")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /File changes/ }));
    expect(screen.queryByText("+first")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /one.ts/ }));
    expect(screen.getByText("+first")).toBeVisible();
    expect(screen.queryByText("+second")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /one.ts/ }));
    expect(screen.queryByText("+first")).toBeNull();
  });

  it("pairs each file approval by turn and item and waits even if the diff is missing", async () => {
    const onRespond = vi.fn(async () => undefined);
    const requests = ["t1", "different"].map((turnId): PendingRequest => ({
      createdAt: 2, requestId: turnId, kind: {
        type: "fileChangeApproval", turnId, itemId: "f1", reason: null, grantRoot: "/repo",
        decisions: [{ id: "allow", kind: "accept", description: null }],
      },
    }));
    renderWithProviders(
      <Timeline snapshot={snapshotWith({ items: timelineItems, pendingRequests: requests })} onRespond={onRespond} />,
    );
    const [first, second] = screen.getAllByRole("region", { name: "File change approval" }).map((node) => within(node));
    expect(first.getByText("/repo")).toBeVisible();
    const diff = first.getByRole("button", { name: /src\/main.rs/ });
    expect(diff).toHaveAttribute("aria-expanded", "false");
    expect(first.queryByText("+new")).toBeNull();
    fireEvent.click(diff);
    expect(first.getByText("+new")).toBeVisible();
    expect(second.queryByText("src/main.rs")).toBeNull();
    expect(second.getByText(/changes have no diff/)).toBeVisible();
    expect(onRespond).not.toHaveBeenCalled();
    fireEvent.click(second.getByText("Approve"));
    await waitFor(() => expect(onRespond).toHaveBeenCalledExactlyOnceWith("different", { kind: "approval", decision: "allow" }));
  });

  it("shows both paths for a pure rename before approval and keeps the missing diff warning", () => {
    const snapshot = snapshotWith({
      items: [{
        id: "rename", turnId: "t1", createdAt: 1,
        kind: {
          type: "fileChange", status: "inProgress",
          files: [{ path: "src/old.rs", movePath: "lib/new.rs", kind: "move", diff: "" }],
        },
      }],
      pendingRequests: [{
        requestId: "approve-rename", createdAt: 2,
        kind: {
          type: "fileChangeApproval", turnId: "t1", itemId: "rename", reason: null, grantRoot: null,
          decisions: [{ id: "allow", kind: "accept", description: null }],
        },
      }],
    });
    renderWithProviders(<Timeline snapshot={snapshot} onRespond={vi.fn()} />);
    const approval = within(screen.getByRole("region", { name: "File change approval" }));
    const name = /src\/old\.rs → lib\/new\.rs/;
    const summary = approval.getByRole("button", { name, expanded: false });
    expect(approval.getByText(/changes have no diff/)).toBeVisible();
    fireEvent.click(summary);
    expect(approval.getByText("No diff content")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /File changes/ }));
    expect(within(screen.getByTestId("file-change-rename")).getByRole("button", { name })).toBeVisible();
  });

  it("shows amendment details and responds with the selected choice ID", async () => {
    const onRespond = vi.fn(async () => undefined);
    const pending: PendingRequest = {
      requestId: "req-approval",
      createdAt: 10,
      kind: {
        type: "commandApproval",
        itemId: "c1",
        turnId: "t1",
        command: "rm -rf build",
        cwd: "/repo",
        reason: "Clean build output",
        decisions: [
          { id: "first", kind: "accept", description: null },
          { id: "session", kind: "acceptForSession", description: null },
          { id: "one", kind: "acceptWithExecpolicyAmendment", description: '["echo","hi"]' },
          { id: "two", kind: "acceptWithExecpolicyAmendment", description: '["echo"]' },
          { id: "no", kind: "decline", description: null },
        ],
      },
    };
    renderWithProviders(
      <Timeline snapshot={snapshotWith({ pendingRequests: [pending] })} onRespond={onRespond} />,
    );

    expect(screen.getByText("rm -rf build")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Approve" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Approve for session" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Decline" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Cancel" })).not.toBeInTheDocument();

    expect(screen.getByRole("button", { name: /Approve and save command rule.*hi/ })).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: /Approve and save command rule.*\["echo"\]/ }));
    await waitFor(() =>
      expect(onRespond).toHaveBeenCalledWith("req-approval", {
        kind: "approval",
        decision: "two",
      }),
    );
  });

  it("collects user-input option and free-form answers", async () => {
    const onRespond = vi.fn(async () => undefined);
    const pending: PendingRequest = {
      requestId: "req-input",
      createdAt: 11,
      kind: {
        type: "userInput",
        itemId: "a1",
        turnId: "t1",
        isBlocking: true,
        questions: [
          {
            id: "q1",
            header: "Scope",
            question: "Where should this apply?",
            options: [
              { label: "Frontend", description: "UI" },
              { label: "Backend", description: "API" },
            ],
            isOther: false,
            isSecret: false,
          },
          {
            id: "q2",
            header: "Notes",
            question: "Anything else?",
            options: [],
            isOther: true,
            isSecret: false,
          },
        ],
      },
    };
    renderWithProviders(
      <Timeline snapshot={snapshotWith({ pendingRequests: [pending] })} onRespond={onRespond} />,
    );

    fireEvent.click(screen.getByRole("button", { name: /Frontend/ }));
    fireEvent.change(screen.getByLabelText("Anything else?"), {
      target: { value: "ship today" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send answer" }));

    await waitFor(() =>
      expect(onRespond).toHaveBeenCalledWith("req-input", {
        kind: "userInput",
        answers: [
          { questionId: "q1", answers: ["Frontend"] },
          { questionId: "q2", answers: ["ship today"] },
        ],
      }),
    );
  });

  it("opens MCP elicitation links and responds with exact actions", async () => {
    const onRespond = vi.fn(async () => undefined);
    const onOpenUrl = vi.fn();
    const pending: PendingRequest = {
      requestId: "req-elicit",
      createdAt: 12,
      kind: {
        type: "mcpElicitation",
        serverName: "oauth",
        mode: "url",
        message: "Authorize the server",
        schemaJson: null,
        url: "https://example.com/authorize",
        elicitationId: "e-1",
      },
    };
    renderWithProviders(
      <Timeline
        snapshot={snapshotWith({ pendingRequests: [pending] })}
        onRespond={onRespond}
        onOpenUrl={onOpenUrl}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /https:\/\/example\.com\/authorize/ }));
    expect(onOpenUrl).toHaveBeenCalledWith("https://example.com/authorize");
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect(onRespond).toHaveBeenCalledWith("req-elicit", {
        kind: "elicitation",
        action: "accept",
        contentJson: null,
        metaJson: null,
      }),
    );
  });

  it("renders Codex 0.179 titled enums and multi-select elicitation schemas", async () => {
    const onRespond = vi.fn(async (_requestId: string, _response: PendingResponse) => undefined);
    const pending: PendingRequest = {
      requestId: "req-elicit-form",
      createdAt: 13,
      kind: {
        type: "mcpElicitation",
        serverName: "deploy",
        mode: "form",
        message: "Choose deployment options",
        schemaJson: JSON.stringify({
          type: "object",
          properties: {
            mode: {
              type: "string",
              title: "Mode",
              oneOf: [
                { const: "fast", title: "Fast mode" },
                { const: "safe", title: "Safe mode" },
              ],
            },
            regions: {
              type: "array",
              title: "Regions",
              minItems: 1,
              items: {
                anyOf: [
                  { const: "us", title: "United States" },
                  { const: "eu", title: "Europe" },
                ],
              },
            },
            retries: {
              type: "integer",
              title: "Retries",
              minimum: 0,
              maximum: 5,
              default: 2,
            },
            channels: {
              type: "array",
              title: "Channels",
              items: { type: "string", enum: ["web", "cli"] },
            },
            enabled: {
              type: "boolean",
              title: "Enable tracing",
              default: true,
            },
            legacy: {
              type: "string",
              title: "Legacy transport",
              enum: ["a", "b"],
              enumNames: ["Alpha", "Beta"],
            },
          },
          required: ["mode", "regions", "retries"],
        }),
        url: null,
        elicitationId: "e-2",
      },
    };

    renderWithProviders(
      <Timeline snapshot={snapshotWith({ pendingRequests: [pending] })} onRespond={onRespond} />,
    );

    fireEvent.change(screen.getByRole("combobox", { name: "Mode" }), {
      target: { value: "safe" },
    });
    fireEvent.click(screen.getByRole("checkbox", { name: "United States" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "web" }));
    fireEvent.change(screen.getByRole("combobox", { name: "Legacy transport" }), {
      target: { value: "b" },
    });
    expect(screen.getByLabelText("Retries")).toHaveValue(2);
    expect(screen.getByRole("checkbox", { name: "Enable tracing" })).toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() => expect(onRespond).toHaveBeenCalledTimes(1));
    const [requestId, response] = onRespond.mock.calls[0];
    expect(requestId).toBe("req-elicit-form");
    expect(response.kind).toBe("elicitation");
    if (response.kind !== "elicitation") throw new Error("expected elicitation response");
    expect(response.action).toBe("accept");
    expect(typeof response.contentJson).toBe("string");
    expect(JSON.parse(response.contentJson as string)).toEqual({
      mode: "safe",
      regions: ["us"],
      retries: 2,
      channels: ["web"],
      enabled: true,
      legacy: "b",
    });
  });

  it("falls back to raw JSON for unsupported elicitation schemas", async () => {
    const onRespond = vi.fn(async () => undefined);
    const pending: PendingRequest = {
      requestId: "req-elicit-raw",
      createdAt: 14,
      kind: {
        type: "mcpElicitation",
        serverName: "custom",
        mode: "openai/form",
        message: "Provide structured data",
        schemaJson: JSON.stringify({
          type: "object",
          properties: { nested: { type: "object", title: "Nested" } },
        }),
        url: null,
        elicitationId: "e-3",
      },
    };
    renderWithProviders(
      <Timeline snapshot={snapshotWith({ pendingRequests: [pending] })} onRespond={onRespond} />,
    );

    const raw = screen.getByPlaceholderText("Enter the response as JSON");
    fireEvent.change(raw, { target: { value: '{"nested":{"ok":true}}' } });
    fireEvent.click(screen.getByRole("button", { name: "Approve" }));
    await waitFor(() =>
      expect(onRespond).toHaveBeenCalledWith("req-elicit-raw", {
        kind: "elicitation",
        action: "accept",
        contentJson: '{"nested":{"ok":true}}',
        metaJson: null,
      }),
    );
  });
});
