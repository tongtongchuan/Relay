import { useRef, useState, type FormEvent } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { FolderOpen, FolderPlus, Trash2 } from "lucide-react";

import { useI18n } from "../i18n";
import { errorMessage, normalizeError } from "../lib/errors";
import { useIpc } from "../lib/ipc/context";
import type { Project, ProjectSettingsUpdate } from "../lib/ipc";
import {
  invalidateProjects,
  isProjectRevisionRejected,
  queryKeys,
  rejectProjectRevision,
  useProjectLocationQuery,
} from "../lib/queries";
import { useAppStore } from "../stores/appStore";
import { Banner } from "./ui/Banner";
import { Button } from "./ui/Button";
import { Modal } from "./ui/Modal";
import { Badge, Spinner } from "./ui/Status";

interface FolderDraft {
  key: string;
  id: string | null;
  path: string;
  primary: boolean;
}

export interface ProjectSettingsModalProps {
  project: Project;
  foldersLocked?: boolean;
  onClose: () => void;
}

export function ProjectSettingsModal({ project, foldersLocked, onClose }: ProjectSettingsModalProps) {
  const { t } = useI18n();
  const ipc = useIpc();
  const queryClient = useQueryClient();
  const nextKey = useRef(0);
  const [expectedFolderRevision] = useState(project.folderRevision);
  // This draft remains blocked even after the list has learned a newer revision.
  const [rejected, setRejected] = useState(() => isProjectRevisionRejected(queryClient, project));
  const refreshed = project.folderRevision !== expectedFolderRevision;
  const conflict = rejected || refreshed;
  const [displayName, setDisplayName] = useState(project.displayName);
  const [folders, setFolders] = useState<FolderDraft[]>(() =>
    project.folders.map((folder) => ({
      key: folder.id,
      id: folder.id,
      path: folder.path,
      primary: folder.id === project.primaryFolderId,
    })),
  );
  const [error, setError] = useState<string | null>(null);
  const [invalid, setInvalid] = useState<{ path: string; checkedAt: number } | null>(null);
  const [busy, setBusy] = useState<"save" | "pick" | "refresh" | null>(null);

  const { data: location, dataUpdatedAt } = useProjectLocationQuery(project);
  const savedPaths = new Map(project.folders.map((folder) => [folder.id, folder.path]));
  const available = new Set(location?.availableRoots ?? []);
  const unavailable = new Set(location?.unavailableRoots ?? []);
  // A save can catch a missing path before the next focus check. Unsaved paths
  // will never appear in the stored project's location until a save succeeds.
  const invalidPath = invalid && folders.some((folder) => folder.path === invalid.path)
    && (dataUpdatedAt <= invalid.checkedAt || !available.has(invalid.path)) ? invalid.path : null;
  if (invalidPath) unavailable.add(invalidPath);
  const saveError = conflict && busy !== "save"
    ? t("error.projectConflict")
    : error ?? (invalidPath ? t("error.projectPathInvalidDetail", { path: invalidPath }) : null);
  const missing = folders.filter((folder) => unavailable.has(folder.path));
  const missingPrimary = missing.find((folder) => folder.primary);
  const availablePaths = folders
    .filter((folder) => available.has(folder.path) && !unavailable.has(folder.path))
    .map((folder) => folder.path);

  const close = () => {
    if (busy === null) onClose();
  };

  const retryRefresh = async () => {
    if (busy !== null) return;
    setBusy("refresh");
    try {
      await invalidateProjects(queryClient);
    } finally {
      setBusy(null);
    }
  };

  const setPrimary = (key: string) => {
    setError(null);
    setFolders((current) =>
      current.map((folder) => ({ ...folder, primary: folder.key === key })),
    );
  };

  const removeFolder = (key: string) => {
    setError(null);
    setFolders((current) =>
      current.length <= 1 ? current : current.filter((folder) => folder.key !== key),
    );
  };

  const pickFolder = async (key?: string) => {
    if (busy !== null) return;
    setBusy("pick");
    try {
      const path = await ipc.dialogPickDirectory();
      if (!path) return;
      setError(null);
      setInvalid((current) => current?.path === path ? null : current);
      if (key === undefined) {
        const folder = { key: `new-${++nextKey.current}`, id: null, path, primary: false };
        setFolders((current) => [...current, folder]);
      } else {
        setFolders((current) =>
          current.map((folder) => folder.key === key ? { ...folder, path } : folder),
        );
      }
    } catch (cause) {
      setError(errorMessage(cause, t));
    } finally {
      setBusy(null);
    }
  };

  const blockedEdit = foldersLocked && (folders.length !== project.folders.length || folders.some(
    ({ id, path, primary }, index) => id !== project.folders[index]?.id ||
      path !== project.folders[index]?.path || primary !== (id === project.primaryFolderId),
  ));

  const save = async (event?: FormEvent) => {
    event?.preventDefault();
    if (busy !== null || blockedEdit || conflict) return;
    const name = displayName.trim();
    if (!name || folders.length === 0) return;
    setBusy("save");
    setError(null);
    const update: ProjectSettingsUpdate = {
      projectId: project.id,
      displayName: name,
      expectedFolderRevision,
      folders: folders.map((folder) => ({
        id: folder.id,
        path: folder.path,
        primary: folder.primary,
      })),
    };
    try {
      const saved = await ipc.projectsUpdateSettings(update);
      queryClient.setQueryData<Project[]>(queryKeys.projects, (current) =>
        current?.map((item) => (item.id === saved.id ? saved : item)),
      );
      await invalidateProjects(queryClient);
      useAppStore.getState().showToast(t("projectSettings.saved"), "success");
      onClose();
    } catch (cause) {
      const { code, detail } = normalizeError(cause);
      if (code === "project.path_invalid" && detail && folders.some((folder) => folder.path === detail)) {
        setInvalid({ path: detail, checkedAt: Date.now() });
      } else if (code === "project.conflict") {
        setRejected(true);
        rejectProjectRevision(queryClient, project.id, expectedFolderRevision);
        await invalidateProjects(queryClient);
      } else {
        setError(errorMessage(cause, t));
      }
    } finally {
      setBusy(null);
    }
  };

  return (
    <Modal
      open
      onClose={busy === null ? close : undefined}
      title={t("projectSettings.title")}
      description={t("projectSettings.description")}
      size="lg"
      closeLabel={t("common.close")}
      footer={
        <>
          <Button variant="ghost" onClick={close} disabled={busy !== null}>
            {t("projectSettings.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="project-settings-form"
            disabled={busy !== null || blockedEdit || conflict || !displayName.trim() || folders.length === 0}
          >
            {busy === "save" ? (
              <>
                <Spinner className="h-3.5 w-3.5" />
                {t("common.saving")}
              </>
            ) : (
              t("common.save")
            )}
          </Button>
        </>
      }
    >
      <form id="project-settings-form" onSubmit={(event) => void save(event)} className="space-y-5">
        {saveError ? (
          <div
            role="alert"
            className="rounded-lg border border-danger/25 bg-danger-soft px-3 py-2 text-xs text-danger"
          >
            {saveError}
          </div>
        ) : null}
        {rejected && !refreshed && busy !== "save" ? (
          <Banner
            tone="warning"
            action={
              <Button size="sm" variant="ghost" disabled={busy !== null} onClick={() => void retryRefresh()}>
                {t("common.retry")}
              </Button>
            }
          >
            {t("projectSettings.refreshFailed")}
          </Banner>
        ) : null}
        {missingPrimary ? (
          <Banner tone="warning">
            {t("projectSettings.primaryUnavailable", {
              path: missingPrimary.path,
              available: availablePaths.join(", ") || "—",
            })}
          </Banner>
        ) : missing.length > 0 ? (
          <Banner tone="warning">
            {t("projectSettings.extraUnavailable", {
              paths: missing.map((folder) => folder.path).join(", "),
            })}
          </Banner>
        ) : null}

        <div>
          <label
            htmlFor="project-settings-name"
            className="mb-1.5 block text-xs font-semibold text-ink-soft"
          >
            {t("projectSettings.name")}
          </label>
          <input
            id="project-settings-name"
            value={displayName}
            onChange={(event) => {
              setDisplayName(event.target.value);
              setError(null);
            }}
            disabled={busy === "save"}
            spellCheck={false}
            className="h-9 w-full rounded-lg border border-line bg-panel px-3 text-sm text-ink outline-none transition-colors placeholder:text-muted-2 focus:border-accent disabled:opacity-60"
          />
        </div>

        {foldersLocked && <Banner tone="info">{t("sidebar.projectBusy")}</Banner>}
        <fieldset disabled={foldersLocked} className="min-w-0 disabled:opacity-60">
          <legend className="text-xs font-semibold text-ink-soft">
            {t("projectSettings.folders")}
          </legend>
          <p className="mt-1 text-xs leading-relaxed text-muted">
            {t("projectSettings.foldersHint")}
          </p>
          <ul aria-label={t("projectSettings.folders")} className="mt-3 space-y-2">
            {folders.map((folder) => {
              const isUnavailable = unavailable.has(folder.path);
              const canLocate = isUnavailable || folder.id === null || savedPaths.get(folder.id) !== folder.path;
              const removeBlocked = folders.length <= 1 || folder.primary;
              const removeHint =
                folders.length <= 1
                  ? t("projectSettings.onlyFolderHint")
                  : folder.primary
                    ? t("projectSettings.removePrimaryHint")
                    : undefined;
              return (
                <li
                  key={folder.key}
                  className="flex items-start gap-3 rounded-xl border border-line bg-panel-2/40 p-3"
                >
                  <input
                    type="radio"
                    name={`project-primary-${project.id}`}
                    checked={folder.primary}
                    onChange={() => setPrimary(folder.key)}
                    disabled={busy !== null}
                    aria-label={t("projectSettings.makePrimaryFor", { path: folder.path })}
                    className="mt-0.5 size-4 shrink-0 accent-[var(--accent)]"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="break-all font-mono text-xs text-ink">
                        {folder.path}
                      </span>
                      {folder.primary ? (
                        <Badge tone="accent">{t("projectSettings.primary")}</Badge>
                      ) : null}
                      {isUnavailable ? (
                        <Badge tone="warning">{t("projectSettings.unavailable")}</Badge>
                      ) : null}
                    </div>
                    {canLocate ? (
                      <div className="mt-2">
                        <Button
                          variant="secondary"
                          size="sm"
                          icon={FolderOpen}
                          disabled={busy !== null}
                          aria-label={t("projectSettings.locateFolderFor", { path: folder.path })}
                          onClick={() => void pickFolder(folder.key)}
                        >
                          {t("projectSettings.locate")}
                        </Button>
                      </div>
                    ) : null}
                    {folder.primary && folders.length > 1 ? (
                      <p className="mt-1.5 text-[11px] text-muted">
                        {t("projectSettings.removePrimaryHint")}
                      </p>
                    ) : null}
                  </div>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    icon={Trash2}
                    disabled={busy !== null || removeBlocked}
                    title={removeHint}
                    aria-label={t("projectSettings.removeFolderFor", { path: folder.path })}
                    onClick={() => removeFolder(folder.key)}
                  />
                </li>
              );
            })}
          </ul>
          <div className="mt-3 flex items-center gap-2">
            <Button
              variant="secondary"
              size="sm"
              icon={FolderPlus}
              disabled={busy !== null}
              onClick={() => void pickFolder()}
            >
              {t("projectSettings.addFolder")}
            </Button>
            {folders.length === 1 ? (
              <span className="text-[11px] text-muted">
                {t("projectSettings.onlyFolderHint")}
              </span>
            ) : null}
          </div>
        </fieldset>
      </form>
    </Modal>
  );
}
