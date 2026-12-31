import { fireEvent, screen } from "@testing-library/react";

// A standalone /plan line toggles the mode without sending the draft below it.
export function togglePlan() {
  const input = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Message Codex…" });
  fireEvent.change(input, { target: { value: "/plan" + (input.value ? "\n" + input.value : "") } });
  fireEvent.keyDown(input, { key: "Enter" });
}
