import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

import { projectTarget } from "../lib/conversations";
import type { DeliveryReceipt, QueuedMessage, RelayIpc } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { createMockIpc, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { DeliveryRecovery, QueueControls } from "./DeliveryStatus";

beforeEach(() => {
  useAppStore.getState().reset();
  useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
});

const head: QueuedMessage = {
  id: 4, text: "later", attachments: [], threadId: "original", createdAt: 1,
  orderIndex: 0, deliveryUncertain: false, heldForImages: false,
};
const target = projectTarget(5);
const receipt: DeliveryReceipt = { threadId: "original", clientId: "lost", revision: 21, queueId: null };

it("pauses the whole queue and confirms the exact changed context before resuming", async () => {
  const { ipc, rerender } = renderWithProviders(<QueueControls head={head} disabled={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Pause queue" }));
  await waitFor(() => expect(ipc.threadQueuePause).toHaveBeenCalledWith(head.threadId));
  const context = { cwd: "/new", roots: ["/new", "/other"], approvalPreset: "fullAccess" as const };
  rerender(<QueueControls head={{ ...head, pause: { type: "configuration", context } }} disabled={false} />);
  expect(screen.getByRole("status")).toHaveTextContent("/new");
  expect(screen.getByRole("status")).toHaveTextContent("/other");
  expect(ipc.threadQueueResume).not.toHaveBeenCalled();
  const button = screen.getByRole("button", { name: "Confirm and resume" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
  await waitFor(() => expect(ipc.threadQueueResume).toHaveBeenCalledWith(head.threadId, context));
});

it("automatically checks an unknown project receipt and requires an explicit retry", async () => {
  const onSettled = vi.fn();
  const deliveryResolve = vi.fn<RelayIpc["deliveryResolve"]>()
    .mockResolvedValueOnce("unknown").mockResolvedValueOnce("retried");
  const ipc = createMockIpc({ deliveryReceipts: async () => [receipt], deliveryResolve });
  renderWithProviders(<DeliveryRecovery target={target} queue={[]} busy={false} archived={false} onSettled={onSettled} />, { ipc });
  await waitFor(() => expect(deliveryResolve).toHaveBeenCalledWith("lost", "check"));
  const button = screen.getByRole("button", { name: "Retry delivery" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
  expect(deliveryResolve).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "Retry anyway" }));
  await waitFor(() => expect(deliveryResolve).toHaveBeenCalledWith("lost", "retry"));
  expect(onSettled).toHaveBeenCalledWith(21);
  expect(ipc.threadStart).not.toHaveBeenCalled();
});

it("links project recovery to its original conversation and cancels without sending", async () => {
  const deliveryResolve = vi.fn<RelayIpc["deliveryResolve"]>()
    .mockResolvedValueOnce("unknown").mockResolvedValueOnce("cancelled");
  const ipc = createMockIpc({ deliveryReceipts: async () => [receipt], deliveryResolve });
  const onSettled = vi.fn();
  renderWithProviders(<DeliveryRecovery target={target} queue={[]} busy={false} archived={false} onSettled={onSettled} />, { ipc });
  await waitFor(() => expect(deliveryResolve).toHaveBeenCalledOnce());
  const discard = screen.getByRole("button", { name: "Discard attempt" });
  await waitFor(() => expect(discard).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: /review|conversation/i }));
  expect(useAppStore.getState().destination).toMatchObject({ projectId: 5, threadId: "original" });
  fireEvent.click(discard);
  await waitFor(() => expect(deliveryResolve).toHaveBeenCalledWith("lost", "cancel"));
  expect(onSettled).toHaveBeenCalledWith(21);
  expect(ipc.threadStart).not.toHaveBeenCalled();
});
