import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";

import { DropdownMenu } from "./Menu";
import { Modal } from "./Modal";

describe("Modal", () => {
  it("limits Escape and Tab to the top dialog and returns to the edited field", async () => {
    const close = vi.fn();
    function Stack() {
      const [quit, setQuit] = useState(false);
      return <>
        <Modal open onClose={close}>
          <input aria-label="Name" data-autofocus />
          <button onClick={() => setQuit(true)}>Request quit</button>
        </Modal>
        <Modal open={quit} onClose={() => setQuit(false)} title="Quit?">
          <button>Leave</button>
        </Modal>
      </>;
    }
    render(<Stack />);
    const input = screen.getByRole("textbox");
    await waitFor(() => expect(input).toHaveFocus());
    fireEvent.change(input, { target: { value: "Unsaved" } });
    fireEvent.click(screen.getByText("Request quit"));
    await waitFor(() => expect(screen.getByRole("dialog", { name: "Quit?" })).toHaveFocus());
    fireEvent.keyDown(window, { key: "Tab", shiftKey: true });
    expect(screen.getByText("Leave")).toHaveFocus();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(close).not.toHaveBeenCalled();
    expect(input).toHaveValue("Unsaved");
    expect(input).toHaveFocus();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(close).toHaveBeenCalledOnce();
  });

  it("closes a menu on Tab and continues from its trigger inside the dialog", async () => {
    const user = userEvent.setup();
    render(<>
      <button>Outside</button>
      <Modal open title="Options">
        <button>First</button>
        <button>Previous</button>
        <DropdownMenu
          trigger={<button>Choose</button>}
          selectedId="one"
          items={[{ id: "one", label: "One", onSelect: vi.fn() }]}
        />
      </Modal>
      <button>Outside</button>
    </>);
    const trigger = screen.getByRole("button", { name: "Choose" });
    await user.click(trigger);
    await user.tab();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(screen.getByRole("button", { name: "First" })).toHaveFocus();
    await user.click(trigger);
    await user.tab({ shift: true });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(screen.getByRole("button", { name: "Previous" })).toHaveFocus();
  });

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
