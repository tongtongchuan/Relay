import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "../stores/appStore";
import { createMockIpc, sampleProbe, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { Onboarding } from "./Onboarding";

describe("Onboarding", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings(sampleSettings);
  });

  it("shows installation steps and re-detects Codex", async () => {
    const ipc = createMockIpc({
      codexProbe: vi.fn(async () => sampleProbe),
    });
    renderWithProviders(
      <Onboarding probe={{ ...sampleProbe, status: "missing", appServerReady: false, executablePath: null, version: null }} />,
      { ipc },
    );

    expect(screen.getByText("Codex CLI was not found")).toBeInTheDocument();
    expect(screen.getByText("npm install -g @openai/codex")).toBeInTheDocument();
    expect(screen.queryByText("codex login")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /detect again/i }));
    await waitFor(() => expect(ipc.codexProbe).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(useAppStore.getState().codexProbe?.status).toBe("ready"));
  });

  it("shows the upgrade instruction and minimum version when Codex is too old", () => {
    renderWithProviders(
      <Onboarding probe={{ ...sampleProbe, status: "versionTooOld", version: "0.170.0" }} />,
    );
    expect(screen.getByText("Codex CLI needs an update")).toBeInTheDocument();
    expect(screen.queryByText("Minimum version")).toBeNull();
    expect(
      screen.getByText(/Relay requires Codex CLI 0\.179\.0 or newer/),
    ).toBeInTheDocument();
    expect(screen.getByText("npm install -g @openai/codex@latest")).toBeInTheDocument();
  });

  it("shows CLI sign-in as optional without a login setup step", () => {
    renderWithProviders(
      <Onboarding
        probe={{ ...sampleProbe, status: "missing", loginStatus: "Not logged in" }}
      />,
    );
    expect(screen.getByText("CLI sign-in (optional)")).toBeInTheDocument();
    expect(screen.getByText("Not logged in")).toBeInTheDocument();
    expect(screen.queryByText("codex login")).not.toBeInTheDocument();
  });

  it("exposes the settings entry while onboarding is blocking the workspace", () => {
    renderWithProviders(<Onboarding probe={{ ...sampleProbe, status: "missing" }} />);
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(useAppStore.getState().settingsOpen).toBe(true);
  });

  it("saves a custom executable path and probes again", async () => {
    const ipc = createMockIpc({
      codexProbe: vi.fn(async () => sampleProbe),
    });
    renderWithProviders(<Onboarding probe={{ ...sampleProbe, status: "missing" }} />, { ipc });

    fireEvent.change(screen.getByLabelText("Custom executable path"), {
      target: { value: "/opt/codex/bin/codex" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save and detect" }));

    await waitFor(() =>
      expect(ipc.settingsUpdate).toHaveBeenCalledWith({
        codexPath: "/opt/codex/bin/codex",
      }),
    );
    await waitFor(() => expect(ipc.codexProbe).toHaveBeenCalled());
  });
});

it("lets users copy drafts and inspect indexed text offline without opening a Codex thread", async () => {
  useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  const copy = vi.fn(async () => undefined);
  Object.defineProperty(navigator, "clipboard", { value: { writeText: copy }, configurable: true });
  const ipc = createMockIpc({
    draftsListTargets: async () => [{ kind: "newIndependent" }],
    draftsGet: async (target) => ({ target, revision: 7, updatedAt: 100, input: { text: "offline note", attachments: [] } }),
    searchConversations: vi.fn(async () => ({
      pending: 0, failed: 0, paused: false, hasMore: false, groups: [
        { threadId: "one", projectId: null, title: "Cached thread", archived: false, titleMatch: null, first: null, moreHits: false },
      ],
    })),
    localMessages: vi.fn(async () => ["Saved message"]),
  });
  renderWithProviders(<Onboarding probe={{ ...sampleProbe, status: "missing", appServerReady: false }} />, { ipc });
  fireEvent.click(screen.getByRole("button", { name: "Read-only workspace" }));
  fireEvent.click(await screen.findByRole("button", { name: /Independent/ }));
  expect(await screen.findByText("offline note")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Copy draft" }));
  await waitFor(() => expect(copy).toHaveBeenCalledWith("offline note"));
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Saved" } });
  await waitFor(() => expect(ipc.searchConversations).toHaveBeenCalledWith(expect.objectContaining({ query: "Saved" })));
  fireEvent.click(await screen.findByText("Cached thread"));
  expect(await screen.findByText("Saved message")).toBeVisible();
  expect(ipc.threadOpen).not.toHaveBeenCalled();
  expect(ipc.threadHistory).not.toHaveBeenCalled();
  expect(ipc.codexProbe).not.toHaveBeenCalled();
  expect(ipc.draftsSave).not.toHaveBeenCalled();
});
