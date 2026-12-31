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

  it("saves alerts independently and mutes projects by ID", async () => {
    const ipc = createMockIpc();
    renderWithProviders(<SettingsModal />, { ipc });
    fireEvent.click(screen.getByRole("tab", { name: "Notifications" }));
    const completed = screen.getByRole("checkbox", { name: "Task completed" });
    expect(completed).toBeChecked();
    fireEvent.click(completed);
    await waitFor(() => expect(completed).not.toBeChecked());
    expect(screen.getByRole("checkbox", { name: "Goal completed" })).toBeChecked();
    const privacy = screen.getByRole("checkbox", { name: /Show status only/ });
    fireEvent.click(privacy);
    await waitFor(() => expect(privacy).toBeChecked());
    expect(ipc.settingsUpdate).toHaveBeenLastCalledWith({
      notifications: { ...sampleSettings.notifications, turnCompleted: false, hideContent: true },
    });
    const mute = await screen.findByRole("checkbox", { name: /Demo Project/ });
    fireEvent.click(mute);
    await waitFor(() => expect(mute).toBeChecked());
    expect(ipc.settingsUpdate).toHaveBeenLastCalledWith({ mutedProjectIds: [1] });
    fireEvent.click(mute);
    await waitFor(() => expect(mute).not.toBeChecked());
    expect(ipc.settingsUpdate).toHaveBeenLastCalledWith({ mutedProjectIds: [] });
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

  it("previews a picked home and saves it for restart without reprobing the current home", async () => {
    const ipc = createMockIpc({
      dialogPickDirectory: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("/work/my home"),
      settingsUpdate: vi.fn(async () => ({
        ...sampleSettings, codexHome: "/work/my home",
        nextCodexHome: { path: "/work/my home", source: "custom" as const },
      })),
    });
    renderWithProviders(<SettingsModal initialTab="codex" />, { ipc });
    expect(screen.getByText("/home/dev/.codex")).toBeVisible();
    const input = screen.getByLabelText("CODEX_HOME");
    fireEvent.change(input, { target: { value: "~/example" } });
    const choose = screen.getByRole("button", { name: "Choose folder" });
    fireEvent.click(choose);
    await waitFor(() => expect(choose).toBeEnabled());
    expect(input).toHaveValue("~/example");
    fireEvent.click(choose);
    await waitFor(() => expect(input).toHaveValue("/work/my home"));
    expect(ipc.settingsUpdate).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Restart now");
    expect(ipc.settingsUpdate).toHaveBeenCalledWith({ codexHome: "/work/my home" });
    expect(screen.getByText("/home/dev/.codex")).toBeVisible();
    expect(screen.getByText("/work/my home")).toBeVisible();
    expect(ipc.codexProbe).not.toHaveBeenCalled();
  });

  it("saves a picked home whose name differs only by a trailing space", async () => {
    const ipc = createMockIpc({ dialogPickDirectory: vi.fn(async () => "/work/dev ") });
    useAppStore.getState().setSettings({ ...sampleSettings, codexHome: "/work/dev" });
    renderWithProviders(<SettingsModal initialTab="codex" />, { ipc });
    fireEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    await waitFor(() => expect(screen.getByLabelText("CODEX_HOME")).toHaveValue("/work/dev "));
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(ipc.settingsUpdate).toHaveBeenCalledWith({ codexHome: "/work/dev " }));
  });

  it("keeps invalid input editable and shows the inherited home after restoring the default", async () => {
    const current = { path: "/custom", source: "custom" as const };
    useAppStore.getState().setSettings({
      ...sampleSettings, codexHome: current.path, activeCodexHome: current, nextCodexHome: current,
    });
    const ipc = createMockIpc({
      settingsUpdate: vi.fn()
        .mockRejectedValueOnce({ code: "codex.home_invalid", message: "Invalid" })
        .mockResolvedValueOnce({
          ...sampleSettings, activeCodexHome: current,
          nextCodexHome: { path: "/inherited", source: "environment" },
        }),
    });
    renderWithProviders(<SettingsModal initialTab="codex" />, { ipc });
    const input = screen.getByLabelText("CODEX_HOME");
    expect(input).toHaveValue("/custom");
    fireEvent.change(input, { target: { value: " relative " } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("absolute path");
    expect(ipc.settingsUpdate).toHaveBeenCalledWith({ codexHome: " relative " });
    expect(input).toHaveValue(" relative ");
    expect(useAppStore.getState().settings?.codexHome).toBe("/custom");
    fireEvent.click(screen.getByRole("button", { name: "Restore default" }));
    expect(await screen.findByText("/inherited")).toBeVisible();
    expect(screen.getByText(/After restart · Environment variable/)).toBeVisible();
    expect(screen.getByText("/custom")).toBeVisible();
    expect(input).toHaveValue("");
    expect(ipc.settingsUpdate).toHaveBeenLastCalledWith({ clearCodexHome: true });
    expect(ipc.codexProbe).not.toHaveBeenCalled();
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

it("saves the new home before requesting a restart and keeps confirmation separate from quit", async () => {
  useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  useAppStore.getState().setSettingsOpen(true);
  const ipc = createMockIpc({
    appRestart: vi.fn(async () => false),
    settingsUpdate: vi.fn(async () => ({ ...sampleSettings, codexHome: "/new" })),
  });
  renderWithProviders(<SettingsModal initialTab="codex" />, { ipc });
  fireEvent.change(screen.getByLabelText("CODEX_HOME"), { target: { value: "/new" } });
  fireEvent.click(screen.getByRole("button", { name: "Save and restart" }));
  await waitFor(() => expect(useAppStore.getState().quitPromptAction).toBe("restart"));
  expect(useAppStore.getState().quitPromptOpen).toBe(true);
  expect(ipc.settingsUpdate).toHaveBeenCalledWith({ codexHome: "/new" });
  expect(ipc.appRestart).toHaveBeenCalledWith(false);
  expect(ipc.appConfirmQuit).not.toHaveBeenCalled();
});
