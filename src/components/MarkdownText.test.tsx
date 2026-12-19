import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { MarkdownText } from "./MarkdownText";

describe("MarkdownText", () => {
  it("renders mixed Markdown blocks, inline styles and chat line breaks", () => {
    const text = [
      "## 变更摘要",
      "保留 **粗体和 *斜体*** 与 `code`",
      "下一行",
      "",
      "> ~~旧版~~",
      "",
      "3. 运行测试",
      "   - [x] 前端",
      "   - [ ] 桌面端",
      "",
      "---",
      "",
      "| 名称 | 数量 |",
      "| :--- | ---: |",
      "| 消息 | 12 |",
    ].join("\n");
    const { container } = render(<MarkdownText text={text} />);

    expect(screen.getByRole("heading", { level: 2 })).toHaveTextContent("变更摘要");
    expect(container.querySelector("strong em")).toHaveTextContent("斜体");
    expect(container.querySelector("p code")).toHaveTextContent("code");
    expect(container.querySelector("p br")).toBeInTheDocument();
    expect(container.querySelector("blockquote del")).toHaveTextContent("旧版");
    expect(container.querySelector("ol")).toHaveAttribute("start", "3");
    const tasks = within(container.querySelector("ol ul")!).getAllByRole("checkbox");
    expect(tasks[0]).toBeChecked();
    expect(tasks[1]).not.toBeChecked();
    expect(tasks[0]).toBeDisabled();
    expect(screen.getByRole("separator")).toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "数量" })).toHaveStyle({ textAlign: "right" });
    expect(screen.getByRole("cell", { name: "12" })).toBeVisible();
  });

  it("renders an unfinished fence and copies the exact code when streaming finishes", async () => {
    const user = userEvent.setup();
    const code = "if (a < b) {\n  console.log('**plain**');\n}";
    const { container, rerender } = render(<MarkdownText text={"~~~ts\n" + code.slice(0, 12)} />);
    const block = container.querySelector("pre code");
    expect(block?.textContent).toBe(code.slice(0, 12));
    rerender(<MarkdownText text={"~~~ts\n" + code + "\n~~~\n\nDone."} />);
    expect(container.querySelector("pre code")).toBe(block);
    expect(block?.textContent).toBe(code);
    expect(screen.getByText("ts")).toBeVisible();
    expect(screen.getByText("Done.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Copy code" }));
    expect(await navigator.clipboard.readText()).toBe(code);
  });

  it("routes web links through Relay and keeps HTML, images and other protocols inert", () => {
    const onOpenUrl = vi.fn();
    const text = [
      "[Docs](https://example.org/path?q=hello#top) and http://example.org",
      "[File](/project/a.ts) [JS](javascript:alert(1)) [Local](file:///tmp/foo)",
      "![Diagram](https://example.org/image.png)",
      "",
      "<img src='https://example.org/raw.png'>",
      "",
      "<script>alert('hello')</script>",
    ].join("\n");
    const { container } = render(<MarkdownText text={text} onOpenUrl={onOpenUrl} />);
    expect(container.querySelector("img, script")).toBeNull();
    expect(container).toHaveTextContent("Diagram");
    expect(container).toHaveTextContent("File JS Local");
    expect(screen.getAllByRole("link")).toHaveLength(2);
    expect(onOpenUrl).not.toHaveBeenCalled();
    expect(fireEvent.click(screen.getByRole("link", { name: "Docs" }))).toBe(false);
    expect(onOpenUrl).toHaveBeenCalledWith("https://example.org/path?q=hello#top");
    fireEvent.click(screen.getByRole("link", { name: "http://example.org" }));
    expect(onOpenUrl).toHaveBeenCalledWith("http://example.org");
  });

  it("keeps footnote references local to each message", () => {
    const note = "See here[^1]\n\n[^1]: Note";
    render(<><MarkdownText text={note} /><MarkdownText text={note} /></>);
    const refs = screen.getAllByRole("link", { name: "1" });
    const targets = refs.map((ref) => document.getElementById(ref.getAttribute("href")!.slice(1)));
    expect(targets[0]).toHaveTextContent("Note");
    expect(targets[1]).toHaveTextContent("Note");
    expect(targets[1]).not.toBe(targets[0]);
    expect(refs[0]).toHaveAccessibleDescription("Footnotes");
    expect(refs[0].getAttribute("aria-describedby")).not.toBe(refs[1].getAttribute("aria-describedby"));
    const scroll = vi.spyOn(targets[1]!, "scrollIntoView");
    fireEvent.click(refs[1]);
    expect(scroll).toHaveBeenCalledOnce();
  });
});
