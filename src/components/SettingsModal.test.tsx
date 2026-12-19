import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { IpcProvider } from "../lib/ipc/context";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSnapshot, sampleProbe, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { SettingsModal } from "./SettingsModal";

describe("SettingsModal", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useThreadStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
    useAppStore.getState().setSettingsOpen(true);
  });

  it("presents theme and language as headings under appearance settings", () => {
    renderWithProviders(<SettingsModal />);
    expect(screen.getByRole("heading", { level: 4, name: "Theme" })).toBeVisible();
    expect(screen.getByRole("heading", { level: 4, name: "Language" })).toBeVisible();
  });

  it("refreshes Codex model and collaboration-mode caches after redetection", async () => {
    const ipc = createMockIpc();
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const invalidate = vi.spyOn(queryClient, "invalidateQueries");
    render(
      <IpcProvider value={ipc}>
        <QueryClientProvider client={queryClient}>
          <SettingsModal />
        </QueryClientProvider>
      </IpcProvider>,
    );

    fireEvent.click(screen.getByRole("tab", { name: "Codex" }));
    fireEvent.click(screen.getByRole("button", { name: "Detect again" }));

    await waitFor(() => expect(ipc.codexProbe).toHaveBeenCalled());
    await waitFor(() => {
      expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.models });
      expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.collaborationModes });
    });
  });

  it("presents CLI sign-in as optional in Codex settings", () => {
    useAppStore.getState().setCodexProbe({ ...sampleProbe, loginStatus: "Not logged in" });
    renderWithProviders(<SettingsModal />);

    fireEvent.click(screen.getByRole("tab", { name: "Codex" }));
    expect(screen.queryByText("Minimum version")).toBeNull();
    expect(screen.getByText(sampleProbe.version!)).toBeVisible();
    expect(screen.getByText("CLI sign-in (optional)")).toBeInTheDocument();
    expect(screen.getByText("Not logged in")).toBeInTheDocument();
    expect(screen.getByText(/CLI sign-in is optional/i)).toBeInTheDocument();
  });

  it("asks for confirmation before installing an update while a thread is running", async () => {
    useAppStore.getState().setAvailableUpdate({
      configured: true,
      available: true,
      currentVersion: "0.1.0",
      version: "0.2.0",
      notes: null,
      message: null,
    });
    useThreadStore
      .getState()
      .upsertSnapshot(makeSnapshot({ threadId: "running-1", status: "running" }));
    const ipc = createMockIpc();
    renderWithProviders(<SettingsModal />, { ipc });

    fireEvent.click(screen.getByRole("tab", { name: "About" }));
    fireEvent.click(screen.getByRole("button", { name: "Install update" }));

    expect(ipc.updaterInstall).not.toHaveBeenCalled();
    expect(useAppStore.getState().settingsOpen).toBe(false);
    expect(useAppStore.getState().quitPromptOpen).toBe(true);
    expect(useAppStore.getState().quitPromptAction).toBe("update");
  });

  it("installs directly when no thread is running", async () => {
    useAppStore.getState().setAvailableUpdate({
      configured: true,
      available: true,
      currentVersion: "0.1.0",
      version: "0.2.0",
      notes: null,
      message: null,
    });
    const ipc = createMockIpc();
    renderWithProviders(<SettingsModal />, { ipc });

    fireEvent.click(screen.getByRole("tab", { name: "About" }));
    fireEvent.click(screen.getByRole("button", { name: "Install update" }));

    await waitFor(() => expect(ipc.updaterInstall).toHaveBeenCalledWith(false));
  });
});
