import { vi } from "vitest";

import { targetKey } from "../lib/conversations";
import type { Draft, RelayIpc } from "../lib/ipc";
import type {
  AppInfo,
  AppSettings,
  CodexProbe,
  CollaborationModeInfo,
  ConversationTarget,
  DraftInput,
  ModelInfo,
  Project,
  Session,
  SessionSummary,
  ThreadSnapshot,
} from "../lib/ipc";

export function makeProject(id: number, displayName: string, path = "/home/dev/demo"): Project {
  const primaryFolderId = `folder-${id}`;
  return {
    id, displayName, primaryFolderId,
    folders: [{ id: primaryFolderId, projectId: id, path }],
    removedAt: null,
    sortOrder: id,
    folderRevision: 1,
    addedAt: 1_700_000_000_000,
  };
}

export const sampleProject = makeProject(1, "Demo Project");

export const sampleSettings: AppSettings = {
  notifications: {
    approval: true, userInput: true, turnCompleted: true, queueCompleted: true,
    goalCompleted: true, turnFailed: true, hideContent: false,
  },
  mutedProjectIds: [],
  independentRoot: null,
  lastIndependentDraft: false,
  theme: "light",
  sourceEditor: "system",
  language: "en",
  defaultApprovalPreset: "readOnly",
  codexPath: null,
  codexHome: null,
  activeCodexHome: { path: "/home/dev/.codex", source: "default" },
  nextCodexHome: { path: "/home/dev/.codex", source: "default" },
  lastProjectId: null,
  lastThreadId: null,
  sidebarVisible: true,
  sidebarLayout: {
    width: 272, collapsedProjects: [], expandedProjects: [],
    pinnedCollapsed: false, projectsCollapsed: false, independentCollapsed: false,
  },
};

export const sampleAppInfo: AppInfo = {
  version: "0.1.0",
  platform: "linux",
};

export const sampleProbe: CodexProbe = {
  status: "ready",
  executablePath: "/usr/local/bin/codex",
  version: "0.179.0",
  minimumVersion: "0.179.0",
  loginStatus: "Logged in",
  appServerReady: true,
  detail: null,
};

export const sampleModels: ModelInfo[] = [
  {
    id: "gpt-5.2",
    model: "gpt-5.2",
    displayName: "GPT-5.2",
    description: "Default model",
    defaultReasoningEffort: "medium",
    supportedReasoningEfforts: [
      { reasoningEffort: "low", description: "Fast" },
      { reasoningEffort: "medium", description: "Balanced" },
      { reasoningEffort: "high", description: "Deep" },
    ],
    isDefault: true,
    hidden: false,
    supportsImages: true,
  },
];

export const sampleModes: CollaborationModeInfo[] = [
  { name: "Default", mode: "default", model: null, reasoningEffort: null },
  { name: "Plan", mode: "plan", model: null, reasoningEffort: null },
];

export function makeSession(overrides: Partial<Session> = {}): Session {
  return {
    threadId: "thread-1",
    projectId: 1,
    directoryId: null,
    forkedFrom: null,
    forkPosition: null,
    lastSentAt: null,
    pinOrder: null,
    readingState: null,
    createdAt: 1_700_000_000_000,
    archivedAt: null,
    codexArchivePending: false,
    missing: false,
    options: {
      model: null,
      thinking: null,
      approvalPreset: "readOnly",
      planMode: false,
    },
    lastOpenedAt: null,
    ...overrides,
  };
}

export function makeSessionSummary(overrides: Partial<SessionSummary> = {}): SessionSummary {
  return {
    session: makeSession(),
    title: "Fix the failing test",
    preview: "Please inspect this repository",
    updatedAt: 1_700_000_100_000,
    codexStatus: "idle",
    ...overrides,
  };
}

export function makeSnapshot(overrides: Partial<ThreadSnapshot> = {}): ThreadSnapshot {
  return {
    threadId: "thread-1",
    projectId: 1,
    directoryId: null,
    parentThreadId: null,
    readOnly: false,
    title: "Fix the failing test",
    status: "idle",
    options: {
      model: null,
      thinking: null,
      approvalPreset: "readOnly",
      planMode: false,
    },
    effectiveModel: "gpt-5.2",
    effectiveReasoningEffort: "medium",
    folderRevision: null,
    projectCwd: null,
    codexApprovalPreset: null,
    contextUsage: null,
    goal: null,
    items: [],
    turns: [],
    pendingRequests: [],
    queue: [],
    activeTurnId: null,
    lastInterrupted: false,
    lastError: null,
    seq: 1,
    ...overrides,
  };
}

export function createMockIpc(overrides: Partial<RelayIpc> = {}): RelayIpc {
  let optionsSeq = 1;
  let revision = 0;
  const held = new Map<number, Draft>();
  const base = {
    appInfo: vi.fn(async () => sampleAppInfo),
    codexProbe: vi.fn(async () => sampleProbe),
    codexDefaults: vi.fn(async () => ({ model: null, thinking: null, approvalPreset: null })),
    projectsList: vi.fn(async () => [sampleProject]),
    projectsAdd: vi.fn<RelayIpc["projectsAdd"]>(async () => ({ kind: "added", project: sampleProject })),
    projectsUpdateSettings: vi.fn<RelayIpc["projectsUpdateSettings"]>(async (update) => {
      const folders = update.folders.map((folder, index) => ({
        id: folder.id ?? `folder-${update.projectId}-new-${index}`,
        projectId: update.projectId,
        path: folder.path,
      }));
      const primary = update.folders.findIndex((folder) => folder.primary);
      return {
        ...makeProject(update.projectId, update.displayName, folders[Math.max(0, primary)]?.path),
        primaryFolderId: folders[Math.max(0, primary)]?.id ?? `folder-${update.projectId}`,
        folderRevision: update.expectedFolderRevision + 1,
        folders,
      };
    }),
    projectsRename: vi.fn(async () => sampleProject),
    projectsRemove: vi.fn(async () => undefined),
    sessionsGet: vi.fn(async (threadId: string) => makeSession({ threadId })),
    resolveTarget: vi.fn<RelayIpc["resolveTarget"]>(async (target) => target.kind === "newIndependent" ? null : ({
      scope: { kind: "project", projectId: target.kind === "newProject" ? target.projectId : 1 },
      cwd: "/home/dev/demo", roots: ["/home/dev/demo"],
      availableRoots: ["/home/dev/demo"], unavailableRoots: [], directory: null, folderRevision: 1,
    })),
    sessionsList: vi.fn<RelayIpc["sessionsList"]>(async (scope) => scope.kind === "independent" ? [] : [
      makeSessionSummary({ session: makeSession({ projectId: scope.projectId }) }),
    ]),
    threadUnsent: vi.fn<RelayIpc["threadUnsent"]>(async () => [[], []]),
    recoverUnsent: vi.fn<RelayIpc["recoverUnsent"]>(async () => ({ kind: "newProject", projectId: 1 })),
    draftsListTargets: vi.fn(async () => []),
    readingSave: vi.fn(async () => undefined),
    draftsHold: vi.fn<RelayIpc["draftsHold"]>(async (target, revision) => {
      const current = await overrides.draftsGet?.(target);
      if (current?.revision === revision) held.set(revision, current);
    }),
    draftsHeld: vi.fn<RelayIpc["draftsHeld"]>(async (target) =>
      [...held.values()].filter((row) => targetKey(row.target) === targetKey(target))),
    draftsDiscardHeld: vi.fn<RelayIpc["draftsDiscardHeld"]>(async (_, revision) => { held.delete(revision); }),
    draftsGet: vi.fn(async () => null),
    draftsSave: vi.fn(async (target: ConversationTarget, input: DraftInput) => ({
      target,
      input,
      revision: ++revision,
      updatedAt: Date.now(),
    })),
    draftsClear: vi.fn(async () => undefined),
    threadOpen: vi.fn(async () => makeSnapshot()),
    threadHistory: vi.fn(async () => ({ items: [], turns: [] })),
    referenceMessages: vi.fn(async () => []),
    referenceLinks: vi.fn(async () => []),
    referencePreview: vi.fn<RelayIpc["referencePreview"]>(async ({ text, references = [] }) =>
      [text.trim(), ...references.map((row) => row.text)].filter(Boolean).join("\n\n")),
    threadFind: vi.fn(async () => ({ total: 0, hits: [] })),
    searchConversations: vi.fn(async () => ({ groups: [], pending: 0, failed: 0, paused: false, hasMore: false })),
    searchIndex: vi.fn(async () => undefined),
    threadReadArchived: vi.fn(async () => ({ items: [], turns: [] })),
    threadExport: vi.fn(async () => true),
    threadStart: vi.fn<RelayIpc["threadStart"]>(async (target) => {
      if (target.kind === "newIndependent") return makeSnapshot({ projectId: null, directoryId: 1 });
      if (target.kind !== "newProject") throw new Error("Expected a new project conversation");
      return makeSnapshot({ projectId: target.projectId });
    }),
    threadResync: vi.fn(async () => makeSnapshot()),
    threadSubmitDraft: vi.fn<RelayIpc["threadSubmitDraft"]>(async (threadId, revision, intent) => {
      held.delete(revision);
      if (intent.type === "steer") return { type: "steered" };
      if (intent.type === "queue") return { type: "queued", item: {
        id: revision, threadId, text: "Queued message", attachments: [], createdAt: Date.now(),
        orderIndex: 0, deliveryUncertain: false,
      } };
      return { type: "turnStarted", turnId: "turn-1" };
    }),
    deliveryReceipts: vi.fn(async () => []),
    deliveryResolve: vi.fn(async () => "unknown" as const),
    threadQueuePause: vi.fn(async () => undefined),
    threadQueueResume: vi.fn(async () => undefined),
    threadQueueRemove: vi.fn(async () => undefined),
    threadInterrupt: vi.fn(async () => undefined),
    threadSetOptions: vi.fn<RelayIpc["threadSetOptions"]>(async (_, options) => ({ options, seq: ++optionsSeq })),
    threadRename: vi.fn(async () => undefined),
    sidebarChange: vi.fn(async () => undefined),
    threadArchive: vi.fn(async (threadId: string) => makeSession({ threadId, archivedAt: Date.now() })),
    threadUnarchive: vi.fn(async (threadId: string) => makeSession({ threadId })),
    threadCleanupMissing: vi.fn(async () => undefined),
    threadDelete: vi.fn(async () => null),
    trashCandidate: vi.fn(async () => null),
    directoryRelocate: vi.fn(async () => undefined),
    threadFork: vi.fn<RelayIpc["threadFork"]>(async () => makeSnapshot({ threadId: "thread-fork" })),
    threadSetGoal: vi.fn(async () => null),
    threadSetGoalPaused: vi.fn(async () => undefined),
    threadClearGoal: vi.fn(async () => undefined),
    subagentOpen: vi.fn(async () => makeSnapshot({ readOnly: true, parentThreadId: "thread-1" })),
    pendingRespond: vi.fn(async () => undefined),
    modelsList: vi.fn(async () => sampleModels),
    collaborationModesList: vi.fn(async () => sampleModes),
    composerInspect: vi.fn<RelayIpc["composerInspect"]>(async (_, kind) =>
      kind === "status" ? { kind, context: null, windows: [], error: null }
        : kind === "mcp" ? { kind, servers: [] } : { kind, skills: [] }),
    filesSearch: vi.fn(async () => []),
    settingsGet: vi.fn(async () => sampleSettings),
    settingsUpdate: vi.fn(async (update: Partial<AppSettings>) => ({
      ...sampleSettings,
      ...update,
    })),
    attachmentSave: vi.fn(async (fileName: string) => ({
      id: "attachment-1",
      path: `/tmp/${fileName}`,
      name: fileName,
      mimeType: "image/png",
    })),
    dialogPickDirectory: vi.fn(async () => null),
    attachmentAdd: vi.fn(async () => ({ attachments: [], error: null })),
    subscribeFileDrop: vi.fn(async () => () => undefined),
    imagePreview: vi.fn<RelayIpc["imagePreview"]>(async () => ({ kind: "ready", src: "data:image/png;base64,AAAA" })),
    shellOpenFile: vi.fn(async () => undefined),
    shellOpenPath: vi.fn(async () => undefined),
    shellOpenUrl: vi.fn(async () => undefined),
    updaterCheck: vi.fn(async () => ({
      configured: false,
      available: false,
      currentVersion: "0.1.0",
      version: null,
      notes: null,
      message: null,
    })),
    updaterInstall: vi.fn(async (_confirmRunning: boolean) => undefined),
    appSetActiveThread: vi.fn(async () => undefined),
    appHasQueue: vi.fn(async () => false),
    appRestart: vi.fn(async () => true),
    localMessages: vi.fn(async () => []),
    appConfirmQuit: vi.fn(async () => undefined),
    subscribe: vi.fn(async () => () => undefined),
    subscribeHiding: vi.fn(async () => () => undefined),
    subscribeQuitRequested: vi.fn(async () => () => undefined),
    subscribeOpenThread: vi.fn(async () => () => undefined),
  } satisfies RelayIpc;

  return { ...base, ...overrides };
}
