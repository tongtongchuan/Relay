import { act, screen } from "@testing-library/react";

import { useAppStore } from "../stores/appStore";
import { makeProject, sampleProject } from "./mockIpc";

export function gate() {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  return { wait, release };
}

export const select = (id: number) => act(() => useAppStore.getState().selectProject(id));
export const projectsList = async () => [sampleProject, makeProject(2, "Second")];
export const openFirst = () => act(() => useAppStore.getState().setActiveThreadId("thread-1", 1));
export const findEditor = () => screen.findByRole("textbox", { name: "Message Codex…" });
