import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { Modal } from "./Modal";

describe("Modal", () => {
  it("traps Tab focus inside the dialog", async () => {
    render(
      <Modal open title="Focus test">
        <button type="button">First action</button>
        <button type="button">Last action</button>
      </Modal>,
    );

    const dialog = screen.getByRole("dialog", { name: "Focus test" });
    const first = screen.getByRole("button", { name: "First action" });
    const last = screen.getByRole("button", { name: "Last action" });
    await waitFor(() => expect(dialog).toHaveFocus());

    last.focus();
    fireEvent.keyDown(window, { key: "Tab" });
    expect(first).toHaveFocus();

    first.focus();
    fireEvent.keyDown(window, { key: "Tab", shiftKey: true });
    expect(last).toHaveFocus();
  });
});
