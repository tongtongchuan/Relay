import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { IpcProvider } from "../lib/ipc/context";
import type {
  Project,
  ProjectSettingsUpdate,
  RelayIpc,
  SessionLocation,
} from "../lib/ipc";
import { queryKeys } from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { createMockIpc, makeProject, sampleSettings } from "../test/mockIpc";
import { renderWithProviders } from "../test/render";
import { ProjectSettingsModal } from "./ProjectSettingsModal";

const mainFolder = { id: "f-main", projectId: 1, path: "/repo/main" };
const extraFolder = { id: "f-extra", projectId: 1, path: "/repo/extra" };

function twoFolderProject(): Project {
  return {
    ...makeProject(1, "Demo", "/repo/main"),
    primaryFolderId: "f-main",
    folderRevision: 2,
    folders: [mainFolder, extraFolder],
  };
}

function projectLocation(overrides: Partial<SessionLocation> = {}): SessionLocation {
  return {
    scope: { kind: "project", projectId: 1 },
    cwd: "/repo/main",
    roots: ["/repo/main", "/repo/extra"],
    availableRoots: ["/repo/main", "/repo/extra"],
    unavailableRoots: [],
    folderRevision: 2,
    directory: null,
    ...overrides,
  };
}

function savedProject(update: ProjectSettingsUpdate): Project {
  const primaryIndex = Math.max(0, update.folders.findIndex((folder) => folder.primary));
  const folders = update.folders.map((folder, index) => ({
    id: folder.id ?? `new-${index}`,
    projectId: update.projectId,
    path: folder.path,
  }));
  return {
    ...twoFolderProject(),
    displayName: update.displayName,
    folderRevision: update.expectedFolderRevision + 1,
    primaryFolderId: folders[primaryIndex]?.id ?? "f-main",
    folders,
  };
}

describe("ProjectSettingsModal", () => {
  beforeEach(() => {
    useAppStore.getState().reset();
    useAppStore.getState().setSettings({ ...sampleSettings, language: "en" });
  });

  it("refreshes Locate controls when a visible window regains focus", async () => {
    const resolveTarget = vi.fn<RelayIpc["resolveTarget"]>(async () => projectLocation());
    const ipc = createMockIpc({ resolveTarget });
    renderWithProviders(<ProjectSettingsModal project={twoFolderProject()} onClose={vi.fn()} />, { ipc });
    await waitFor(() => expect(resolveTarget).toHaveBeenCalledOnce());
    fireEvent(window, new Event("blur"));
    resolveTarget.mockResolvedValue(projectLocation({
      availableRoots: ["/repo/main"],
      unavailableRoots: ["/repo/extra"],
    }));
    fireEvent(window, new Event("focus"));
    const locate = await screen.findByRole("button", { name: "Locate /repo/extra" });
    expect(locate).toBeEnabled();
    fireEvent(window, new Event("blur"));
    resolveTarget.mockResolvedValue(projectLocation());
    fireEvent(window, new Event("focus"));
    await waitFor(() => expect(locate).not.toBeInTheDocument());
  });

  it("edits a local copy, enforces primary removal rules, and saves all folders together", async () => {
    const onClose = vi.fn();
    const update = vi.fn<RelayIpc["projectsUpdateSettings"]>(async (input) => savedProject(input));
    const pick = vi.fn(async () => "/repo/third");
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () => projectLocation()),
      projectsUpdateSettings: update,
      dialogPickDirectory: pick,
    });
    renderWithProviders(
      <ProjectSettingsModal project={twoFolderProject()} onClose={onClose} />,
      { ipc },
    );

    const name = screen.getByLabelText("Project name");
    fireEvent.change(name, { target: { value: "  Research  " } });
    const mainRadio = screen.getByRole("radio", { name: "Make /repo/main the primary folder" });
    const extraRadio = screen.getByRole("radio", { name: "Make /repo/extra the primary folder" });
    expect(mainRadio).toBeChecked();
    expect(extraRadio).not.toBeChecked();
    expect(screen.getByRole("button", { name: "Remove /repo/main" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Remove /repo/extra" })).toBeEnabled();

    fireEvent.click(extraRadio);
    expect(extraRadio).toBeChecked();
    expect(screen.getByRole("button", { name: "Remove /repo/main" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Remove /repo/extra" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Remove /repo/main" }));
    expect(screen.queryByText("/repo/main")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    expect(await screen.findByText("/repo/third")).toBeVisible();
    expect(pick).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
    expect(update).toHaveBeenCalledWith({
      projectId: 1,
      displayName: "Research",
      expectedFolderRevision: 2,
      folders: [
        { id: "f-extra", path: "/repo/extra", primary: true },
        { id: null, path: "/repo/third", primary: false },
      ],
    });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("cannot submit a stale folder list with a newer revision after a project refresh", () => {
    const project = { ...twoFolderProject(), folders: [mainFolder], folderRevision: 1 };
    const onClose = vi.fn();
    const view = renderWithProviders(<ProjectSettingsModal project={project} onClose={onClose} />);
    fireEvent.change(screen.getByLabelText("Project name"), { target: { value: "Edited" } });
    view.rerender(<ProjectSettingsModal project={twoFolderProject()} onClose={onClose} />);
    expect(screen.getByRole("alert")).toHaveTextContent("Project folders changed while you were editing");
    expect(screen.getByLabelText("Project name")).toHaveValue("Edited");
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    fireEvent.submit(screen.getByLabelText("Project name").closest("form")!);
    expect(view.ipc.projectsUpdateSettings).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("discards edits and picker choices on cancel without calling save", async () => {
    const onClose = vi.fn();
    const update = vi.fn();
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () => projectLocation()),
      projectsUpdateSettings: update,
      dialogPickDirectory: vi.fn(async () => "/repo/third"),
    });
    renderWithProviders(
      <ProjectSettingsModal project={twoFolderProject()} onClose={onClose} />,
      { ipc },
    );
    fireEvent.change(screen.getByLabelText("Project name"), { target: { value: "Changed" } });
    fireEvent.click(screen.getByRole("button", { name: "Add folder" }));
    expect(await screen.findByText("/repo/third")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(update).not.toHaveBeenCalled();
    expect(ipc.projectsRename).not.toHaveBeenCalled();
  });

  it("keeps at least one folder and disables saving an empty name", () => {
    const single = { ...twoFolderProject(), folders: [mainFolder], primaryFolderId: "f-main" };
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () =>
        projectLocation({ roots: ["/repo/main"], availableRoots: ["/repo/main"] })),
    });
    renderWithProviders(<ProjectSettingsModal project={single} onClose={vi.fn()} />, { ipc });
    expect(screen.getByRole("button", { name: "Remove /repo/main" })).toBeDisabled();
    expect(screen.getByText("A project must keep at least one folder.")).toBeVisible();
    fireEvent.change(screen.getByLabelText("Project name"), { target: { value: "   " } });
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("shows stale, duplicate-path and invalid-path errors without dropping the local copy", async () => {
    const update = vi.fn<RelayIpc["projectsUpdateSettings"]>()
      .mockRejectedValueOnce({
        code: "project.conflict",
        message: "Project folders changed while editing",
      })
      .mockRejectedValueOnce({
        code: "project.already_exists",
        message: "Folder already belongs to this project",
        detail: "/repo/extra",
      })
      .mockRejectedValueOnce({
        code: "project.path_invalid",
        message: "Directory does not exist",
        detail: "/repo/missing",
      });
    const onClose = vi.fn();
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () => projectLocation()),
      projectsUpdateSettings: update,
    });
    renderWithProviders(
      <ProjectSettingsModal project={twoFolderProject()} onClose={onClose} />,
      { ipc },
    );
    fireEvent.change(screen.getByLabelText("Project name"), { target: { value: "Edited" } });

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Project folders changed while you were editing. Reopen project settings and try again.",
    );
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Project name")).toHaveValue("Edited");

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "This folder is already in this project: /repo/extra",
      ),
    );

    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Choose an existing folder: /repo/missing",
      ),
    );
    expect(update).toHaveBeenCalledTimes(3);
    expect(onClose).not.toHaveBeenCalled();
  });

  it("marks an unavailable primary folder and relocates it while preserving its identity", async () => {
    const update = vi.fn<RelayIpc["projectsUpdateSettings"]>(async (input) => savedProject(input));
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () =>
        projectLocation({
          availableRoots: ["/repo/extra"],
          unavailableRoots: ["/repo/main"],
        })),
      projectsUpdateSettings: update,
      dialogPickDirectory: vi.fn(async () => "/repo/new-main"),
    });
    renderWithProviders(
      <ProjectSettingsModal project={twoFolderProject()} onClose={vi.fn()} />,
      { ipc },
    );
    expect(await screen.findByText(/Primary folder is unavailable: \/repo\/main/)).toBeVisible();
    expect(screen.getByText("Unavailable")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "Locate /repo/main" }));
    expect(await screen.findByText("/repo/new-main")).toBeVisible();
    expect(screen.queryByText("Unavailable")).toBeNull();
    expect(screen.getByRole("radio", { name: "Make /repo/new-main the primary folder" })).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(update).toHaveBeenCalledTimes(1));
    expect(update).toHaveBeenCalledWith({
      projectId: 1,
      displayName: "Demo",
      expectedFolderRevision: 2,
      folders: [
        { id: "f-main", path: "/repo/new-main", primary: true },
        { id: "f-extra", path: "/repo/extra", primary: false },
      ],
    });
  });

  it("warns about an unavailable additional folder separately from the primary", async () => {
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () =>
        projectLocation({
          availableRoots: ["/repo/main"],
          unavailableRoots: ["/repo/extra"],
        })),
    });
    renderWithProviders(
      <ProjectSettingsModal project={twoFolderProject()} onClose={vi.fn()} />,
      { ipc },
    );
    expect(await screen.findByText(/excluded until they return: \/repo\/extra/)).toBeVisible();
    expect(screen.queryByText(/Primary folder is unavailable/)).toBeNull();
    expect(screen.getByRole("button", { name: "Locate /repo/extra" })).toBeEnabled();
  });

  it("invalidates location, project list and Codex defaults after saving", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
    });
    const defaultsKey = [...queryKeys.codexDefaults, "project-1"];
    queryClient.setQueryData(defaultsKey, { model: "old", thinking: null, approvalPreset: null });
    const ipc = createMockIpc({
      resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async () => projectLocation()),
      projectsUpdateSettings: vi.fn<RelayIpc["projectsUpdateSettings"]>(async (input) =>
        savedProject(input)),
    });
    render(
      <IpcProvider value={ipc}>
        <QueryClientProvider client={queryClient}>
          <ProjectSettingsModal project={twoFolderProject()} onClose={vi.fn()} />
        </QueryClientProvider>
      </IpcProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(queryClient.getQueryState(defaultsKey)?.isInvalidated).toBe(true));
  });
});
