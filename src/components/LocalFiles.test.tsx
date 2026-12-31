import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { PhysicalPosition } from "@tauri-apps/api/dpi";
import { beforeEach, expect, it, vi } from "vitest";

import { sessionTarget } from "../lib/conversations";
import type { Attachment, RelayIpc, TimelineItem } from "../lib/ipc";
import { useAppStore } from "../stores/appStore";
import { useThreadStore } from "../stores/threadStore";
import { createMockIpc, makeSnapshot, sampleModels, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { gate } from "../test/workspace";
import { Composer } from "./Composer";
import { LocalImage } from "./LocalImage";
import { SettingsModal } from "./SettingsModal";
import { Timeline } from "./Timeline";

const target = sessionTarget("thread-1");
const image = { id: "image", name: "plot.png", path: "/attachments/plot.png", mimeType: "image/png" };
const report = { id: "file", name: "report.pdf", path: "/repo/report.pdf", mimeType: null };
const folder = { id: "folder", name: "archive.png", path: "/repo/archive.png", mimeType: "inode/directory" };
const selected = (...attachments: Attachment[]) => ({ attachments, error: null });
const editor = () => screen.getByRole("textbox", { name: "Message Codex…" });

beforeEach(() => {
  useThreadStore.getState().reset();
  useAppStore.getState().reset();
  useAppStore.getState().setSettings(sampleSettings);
});

it("passes decoded local links and their first line to the native opener with the conversation ID", () => {
  const text = [
    "[Source](src/%E5%9B%BE%20a.ts#L8-L12)",
    "[Report](file:///tmp/report%23a.pdf)",
    "[Folder](../docs/)",
    "[Win](C:/src/test.rs:23:2)",
    "[URL](https://example.com/abc#L45)",
    "[Bad](javascript:alert(1)) [Share](file://remote/share) [UNC](//remote/share) [Encoded](%2F%2Fhost/foo)",
  ].join(" ");
  const items: TimelineItem[] = [{ id: "m", turnId: "t", createdAt: 0, kind: { type: "assistantMessage", text } }];
  const openUrl = vi.fn();
  const { ipc } = renderWithProviders(<Timeline onOpenUrl={openUrl} snapshot={makeSnapshot({ items })} />);
  expect(screen.getAllByRole("link")).toHaveLength(5);
  expect(ipc.shellOpenFile).not.toHaveBeenCalled();
  for (const name of ["Source", "Report", "Folder", "Win", "URL"]) {
    expect(fireEvent.click(screen.getByRole("link", { name }))).toBe(false);
  }
  expect(vi.mocked(ipc.shellOpenFile).mock.calls).toEqual([
    [target, "src/图 a.ts", 8], [target, "/tmp/report#a.pdf", null],
    [target, "../docs/", null], [target, "C:/src/test.rs", 23],
  ]);
  expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://example.com/abc#L45");
});

it("previews local attachments, generated images and Markdown without fetching remote resources", async () => {
  const items: TimelineItem[] = [
    { id: "u", turnId: "t", createdAt: 0, kind: { type: "userMessage", text: "",
      attachments: [image, { ...image, id: "url", path: "https://example.com/x.png" }, folder] } },
    { id: "g", turnId: "t", createdAt: 1, kind: { type: "image", path: "/art/drawing.png" } },
    { id: "r", turnId: "t", createdAt: 2, kind: { type: "image", path: "https://example.com/remote.png" } },
    { id: "a", turnId: "t", createdAt: 3, kind: { type: "assistantMessage", text: [
      "![Chart](./chart.png) ![Network](//example.com/photo.png)",
      "![External](https://example.com/image.png) ![Inline](data:image/png;base64,123)",
    ].join(" ") } },
  ];
  const { ipc } = renderWithProviders(<Timeline snapshot={makeSnapshot({ items })} />);
  expect(await screen.findByRole("img", { name: "Chart" })).toBeVisible();
  expect(screen.getByRole("img", { name: "plot.png" })).toBeVisible();
  expect(screen.getByRole("img", { name: "drawing.png" })).toBeVisible();
  expect(screen.getByText("External")).toBeVisible();
  expect(screen.getByText("Network")).toBeVisible();
  expect(vi.mocked(ipc.imagePreview).mock.calls).toEqual([
    [target, image.path, null], [target, "/art/drawing.png", null], [target, "./chart.png", null],
  ]);
  fireEvent.click(screen.getByRole("button", { name: /Enlarge image.*drawing/ }));
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByRole("img")).toHaveAttribute("src", "data:image/png;base64,AAAA");
  fireEvent.click(within(dialog).getByText("Actual size"));
  expect(within(dialog).getByText("Fit to window")).toBeVisible();
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("requires an explicit choice on the full canonical path for an outside image", async () => {
  const path = "/outside/actual.png";
  const ipc = createMockIpc({
    imagePreview: vi.fn<RelayIpc["imagePreview"]>(async (_, __, confirmed) =>
      confirmed === path ? { kind: "ready", src: "data:image/png;base64,AAAA" } : { kind: "outside", path }),
  });
  renderWithProviders(<LocalImage target={target} path="link.png" />, { ipc });
  fireEvent.click(await screen.findByRole("button", { name: /Open.*link/ }));
  expect(screen.getByText(path)).toBeVisible();
  fireEvent.click(screen.getByText("Cancel"));
  expect(ipc.imagePreview).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("img")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Open.*link/ }));
  fireEvent.click(screen.getByRole("button", { name: "Open" }));
  expect(await screen.findByRole("img", { name: "link.png" })).toBeVisible();
  expect(ipc.imagePreview).toHaveBeenLastCalledWith(target, "link.png", path);
});

it("adds multiple files and folders to a text-only draft without treating directory names as images", async () => {
  const ipc = createMockIpc({
    attachmentAdd: vi.fn<RelayIpc["attachmentAdd"]>().mockResolvedValueOnce(selected(report))
      .mockResolvedValueOnce(selected(folder, { ...folder, id: "two", name: "logs", path: "/repo/logs" })),
  });
  const models = [{ ...sampleModels[0], supportsImages: false }];
  renderWithProviders(<Composer target={target} snapshot={makeSnapshot()} draft={null} models={models} />, { ipc });
  expect(screen.getByRole("button", { name: "Add image" })).toBeDisabled();
  for (const [action, name] of [["Select files", "report.pdf"], ["Select folders", "logs"]]) {
    fireEvent.click(screen.getByRole("button", { name: "Add files or folders" }));
    fireEvent.click(screen.getByRole("menuitem", { name: action }));
    expect(await screen.findByText(name)).toBeVisible();
  }
  expect(vi.mocked(ipc.attachmentAdd).mock.calls).toEqual([[{ kind: "files" }, false], [{ kind: "folders" }, false]]);
  expect(ipc.imagePreview).not.toHaveBeenCalled();
  fireEvent.keyDown(editor(), { key: "Enter" });
  await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledOnce());
  expect(ipc.draftsSave).toHaveBeenCalledWith(target, { text: "", attachments: [report, folder, expect.objectContaining({ name: "logs" })] });
});

it("accepts native mixed drops inside the composer and holds delivery until the batch settles", async () => {
  const ipc = createMockIpc();
  const paths = [image.path, folder.path, report.path];
  const batch = gate();
  vi.mocked(ipc.attachmentAdd).mockReturnValue(batch.wait.then(() => selected(image, folder, report)));
  const { unmount } = renderWithProviders(<Composer target={target} snapshot={makeSnapshot()} draft={null} models={sampleModels} />, { ipc });
  const handler = vi.mocked(ipc.subscribeFileDrop).mock.calls[0][0];
  const box = editor().closest(".composer-box")!;
  vi.spyOn(box, "getBoundingClientRect").mockReturnValue(new DOMRect(20, 20, 80, 80));
  fireEvent.change(editor(), { target: { value: "before" } });
  act(() => handler({ type: "drop", paths, position: new PhysicalPosition(1, 1) }));
  expect(ipc.attachmentAdd).not.toHaveBeenCalled();
  const position = new PhysicalPosition(50, 50);
  act(() => handler({ type: "over", position }));
  expect(screen.getByText(/Drop files/)).toBeVisible();
  act(() => handler({ type: "drop", paths, position }));
  expect(ipc.attachmentAdd).toHaveBeenCalledExactlyOnceWith({ kind: "drop", paths }, true);
  fireEvent.change(editor(), { target: { value: "while importing" } });
  fireEvent.keyDown(editor(), { key: "Enter" });
  expect(ipc.threadSubmitDraft).not.toHaveBeenCalled();
  await act(async () => batch.release());
  expect(await screen.findByRole("img", { name: "plot.png" })).toBeVisible();
  expect(screen.getAllByRole("button", { name: "Remove attachment" })).toHaveLength(3);
  fireEvent.keyDown(editor(), { key: "Enter" });
  await waitFor(() => expect(ipc.threadSubmitDraft).toHaveBeenCalledOnce());
  expect(ipc.draftsSave).toHaveBeenCalledWith(target, { text: "while importing", attachments: [image, folder, report] });
  unmount();
  handler({ type: "drop", paths, position });
  expect(ipc.attachmentAdd).toHaveBeenCalledTimes(1);
});

it("changes the preferred source editor in settings", async () => {
  useAppStore.getState().setSettingsOpen(true);
  const { ipc } = renderWithProviders(<SettingsModal />);
  const picker = screen.getByRole("combobox", { name: "Source code editor" });
  expect(picker).toHaveValue("system");
  fireEvent.change(picker, { target: { value: "vsCode" } });
  await waitFor(() => expect(ipc.settingsUpdate).toHaveBeenCalledWith({ sourceEditor: "vsCode" }));
});

it("keeps two same-named images distinguishable and removable after a multi-select", async () => {
  const other = { ...image, id: "another", path: "/attachments/another/plot.png" };
  const ipc = createMockIpc({
    attachmentAdd: vi.fn(async () => selected(image, other)),
    imagePreview: vi.fn<RelayIpc["imagePreview"]>(async (_, path) =>
      ({ kind: "ready", src: "data:image/png;base64," + (path === image.path ? "AAAA" : "BBBB") })),
  });
  renderWithProviders(<Composer target={target} snapshot={makeSnapshot()} draft={null} models={sampleModels} />, { ipc });
  fireEvent.click(screen.getByRole("button", { name: "Add image" }));
  await waitFor(() => expect(screen.getAllByRole("img", { name: image.name })).toHaveLength(2));
  expect(ipc.attachmentAdd).toHaveBeenCalledExactlyOnceWith({ kind: "images" }, true);
  fireEvent.click(screen.getAllByRole("button", { name: /Enlarge image/ })[1]);
  expect(within(screen.getByRole("dialog")).getByRole("img")).toHaveAttribute("src", "data:image/png;base64,BBBB");
  fireEvent.keyDown(window, { key: "Escape" });
  fireEvent.click(screen.getAllByRole("button", { name: "Remove attachment" })[1]);
  expect(screen.getByRole("img", { name: image.name })).toHaveAttribute("src", "data:image/png;base64,AAAA");
});

it("never follows an unexpected remote image source returned for a local file", async () => {
  const ipc = createMockIpc({
    imagePreview: vi.fn<RelayIpc["imagePreview"]>(async () => ({ kind: "ready", src: "https://example.com/image" })),
  });
  const { container } = renderWithProviders(<LocalImage target={target} path="image.png" />, { ipc });
  expect(await screen.findByLabelText("Image preview unavailable")).toBeVisible();
  expect(container.querySelector("img")).toBeNull();
});
