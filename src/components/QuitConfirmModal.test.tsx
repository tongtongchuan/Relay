import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";

import { useAppStore } from "../stores/appStore";
import { createMockIpc } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { QuitConfirmModal } from "./QuitConfirmModal";

describe("QuitConfirmModal", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
  });

  it("confirms running threads before an update install", async () => {
    const app = useAppStore.getState();
    app.setQuitPromptAction("update");
    app.setQuitPromptOpen(true);
    const ipc = createMockIpc();
    renderWithProviders(<QuitConfirmModal runningCount={2} />, { ipc });

    expect(screen.getByText("Install update and restart?")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("button", { name: "Install and restart" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "Install and restart" }));

    await waitFor(() => expect(ipc.updaterInstall).toHaveBeenCalledWith(true));
    expect(ipc.appConfirmQuit).not.toHaveBeenCalled();
  });

  it("warns about discarded queues even if nothing is running", async () => {
    useAppStore.getState().setQuitPromptOpen(true);
    const ipc = createMockIpc({ appHasQueue: async () => true });
    renderWithProviders(<QuitConfirmModal runningCount={0} />, { ipc });
    expect(await screen.findByText("Unsent queued messages will be discarded when Relay quits.")).toBeInTheDocument();
    expect(screen.queryByText(/still running/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(ipc.appConfirmQuit).not.toHaveBeenCalled();
  });

  it("keeps the normal quit confirmation when action is quit", async () => {
    const app = useAppStore.getState();
    app.setQuitPromptAction("quit");
    app.setQuitPromptOpen(true);
    const ipc = createMockIpc();
    renderWithProviders(<QuitConfirmModal runningCount={1} />, { ipc });

    expect(screen.getByText("Quit Relay?")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("button", { name: "Quit anyway" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "Quit anyway" }));

    await waitFor(() => expect(ipc.appConfirmQuit).toHaveBeenCalled());
    expect(ipc.updaterInstall).not.toHaveBeenCalled();
  });
});
