import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { useAppStore } from "./stores/appStore";
import { useThreadStore } from "./stores/threadStore";
import { createMockIpc, sampleProbe, sampleSettings } from "./test/mockIpc";
import { renderWithProviders } from "./test/render";
import App from "./App";

describe("App bootstrap", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useThreadStore.getState().reset();
  });

  it("blocks the workspace while Codex needs setup and enters it after a successful redetect", async () => {
    const missing = {
      ...sampleProbe,
      status: "missing" as const,
      executablePath: null,
      version: null,
      loginStatus: null,
      appServerReady: false,
    };
    const ipc = createMockIpc({
      codexProbe: vi
        .fn()
        .mockResolvedValueOnce(missing)
        .mockResolvedValue(sampleProbe),
      settingsGet: vi.fn(async () => sampleSettings),
    });

    renderWithProviders(<App />, { ipc });
    expect(await screen.findByText("Codex CLI was not found")).toBeInTheDocument();
    expect(ipc.projectsList).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(await screen.findByRole("dialog", { name: "Settings" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close settings" }));

    fireEvent.click(screen.getByRole("button", { name: /detect again/i }));
    await waitFor(() => expect(useAppStore.getState().codexProbe?.status).toBe("ready"));
    expect(await screen.findByText("Start a conversation")).toBeInTheDocument();
    await waitFor(() => expect(ipc.projectsList).toHaveBeenCalled());
  });

  it("restores the last project and shows a draft composer when no thread was remembered", async () => {
    const ipc = createMockIpc({
      settingsGet: vi.fn(async () => ({
        ...sampleSettings,
        lastProjectId: 1,
        lastThreadId: null,
      })),
    });
    renderWithProviders(<App />, { ipc });

    expect(await screen.findByText("Start a conversation")).toBeInTheDocument();
    expect(screen.getAllByText("Demo Project").length).toBeGreaterThan(0);
    expect(await screen.findByRole("textbox", { name: "Message Codex…" })).toBeInTheDocument();
    expect(useAppStore.getState().activeProjectId).toBe(1);
  });

  it("enters the workspace when Codex uses API-key auth without CLI sign-in", async () => {
    const ipc = createMockIpc({
      codexProbe: vi.fn(async () => ({ ...sampleProbe, loginStatus: "Not logged in" })),
    });
    renderWithProviders(<App />, { ipc });

    expect(await screen.findByText("Start a conversation")).toBeInTheDocument();
    expect(useAppStore.getState().codexProbe?.status).toBe("ready");
  });

  it("checks for updates once at startup and exposes an available update in settings", async () => {
    const update = {
      configured: true,
      available: true,
      currentVersion: "0.1.0",
      version: "0.2.0",
      notes: "Release notes",
      message: null,
    };
    const ipc = createMockIpc({
      updaterCheck: vi.fn(async () => update),
    });
    renderWithProviders(<App />, { ipc });

    expect(await screen.findByText(/Relay 0\.2\.0 is available/)).toBeInTheDocument();
    await waitFor(() => expect(useAppStore.getState().availableUpdate?.version).toBe("0.2.0"));
    expect(ipc.updaterCheck).toHaveBeenCalledTimes(1);

    act(() => useAppStore.getState().setSettingsOpen(true));
    fireEvent.click(await screen.findByRole("tab", { name: "About" }));
    expect(await screen.findByText("Version 0.2.0 is available.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Install update" })).toBeInTheDocument();
  });
});
