import { fireEvent } from "@testing-library/react";

export function pasteImages(editor: HTMLElement, ...names: string[]) {
  const items = names.map((name) => ({
    kind: "file",
    type: "image/png",
    getAsFile: () => new File(["data"], name, { type: "image/png" }),
  }));
  fireEvent.paste(editor, { clipboardData: { items } });
}
