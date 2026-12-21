import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import { commands, events } from "./bindings";

import type {
  AppInfo,
  AppSettings,
  Attachment,
  CodexDefaults,
  CodexProbe,
  CollaborationModeInfo,
  CoreEvent,
  Draft,
  DraftOptions,
  FileSearchResult,
  ModelInfo,
  PendingResponse,
  Project,
  QueuedMessage,
  SendOutcome,
  SessionSummary,
  SettingsUpdate,
  ThreadGoal,
  ThreadOptions,
  ThreadOptionsUpdate,
  ThreadSnapshot,
  TimelineItem,
  UpdateCheckResult,
} from "./types";

export interface RelayIpc {
  appInfo(): Promise<AppInfo>;
  codexProbe(): Promise<CodexProbe>;
  codexDefaults(projectId: number): Promise<CodexDefaults>;

  projectsList(): Promise<Project[]>;
  projectsAdd(path: string): Promise<Project>;
  projectsRename(projectId: number, displayName: string): Promise<Project>;
  projectsRemove(projectId: number): Promise<void>;

  sessionsList(projectId: number, includeArchived?: boolean): Promise<SessionSummary[]>;
  draftsGet(projectId: number): Promise<Draft | null>;
  draftsSave(projectId: number, text: string, attachments: Attachment[], options: DraftOptions | null): Promise<Draft>;
  draftsClear(projectId: number): Promise<void>;

  threadOpen(threadId: string): Promise<ThreadSnapshot>;
  threadReadArchived(threadId: string): Promise<TimelineItem[]>;
  threadStart(projectId: number, text: string, attachments: Attachment[], options: DraftOptions | null): Promise<ThreadSnapshot>;
  threadResync(threadId: string): Promise<ThreadSnapshot>;
  threadSend(threadId: string, text: string, attachments: Attachment[]): Promise<SendOutcome>;
  threadSteer(threadId: string, text: string, attachments: Attachment[], expectedTurnId: string): Promise<void>;
  threadQueueAdd(threadId: string, text: string, attachments: Attachment[], expectedTurnId: string): Promise<QueuedMessage>;
  threadQueueRemove(threadId: string, itemId: number): Promise<void>;
  threadInterrupt(threadId: string): Promise<void>;
  threadSetOptions(threadId: string, options: ThreadOptions): Promise<ThreadOptionsUpdate>;
  threadRename(threadId: string, name: string): Promise<void>;
  threadArchive(threadId: string): Promise<void>;
  threadUnarchive(threadId: string): Promise<void>;
  threadCleanupMissing(threadId: string): Promise<void>;
  threadDelete(threadId: string): Promise<void>;
  threadFork(threadId: string): Promise<ThreadSnapshot>;
  threadCompact(threadId: string): Promise<void>;
  threadSetGoal(threadId: string, objective: string): Promise<ThreadGoal | null>;
  threadClearGoal(threadId: string): Promise<void>;
  subagentOpen(parentThreadId: string, childThreadId: string): Promise<ThreadSnapshot>;

  pendingRespond(threadId: string, requestId: string, response: PendingResponse): Promise<void>;

  modelsList(): Promise<ModelInfo[]>;
  collaborationModesList(): Promise<CollaborationModeInfo[]>;
  filesSearch(projectId: number, query: string): Promise<FileSearchResult[]>;

  settingsGet(): Promise<AppSettings>;
  settingsUpdate(update: SettingsUpdate): Promise<AppSettings>;

  attachmentSave(fileName: string, bytesBase64: string): Promise<Attachment>;
  dialogPickDirectory(): Promise<string | null>;
  dialogPickImage(): Promise<string | null>;
  shellOpenPath(path: string): Promise<void>;
  shellOpenUrl(url: string): Promise<void>;
  updaterCheck(): Promise<UpdateCheckResult>;
  updaterInstall(confirmRunning: boolean): Promise<void>;
  appSetActiveThread(threadId: string | null): Promise<void>;
  appConfirmQuit(): Promise<void>;

  subscribe(handler: (event: CoreEvent) => void): Promise<UnlistenFn>;
  subscribeQuitRequested(handler: () => void): Promise<UnlistenFn>;
  subscribeOpenThread(handler: (threadId: string) => void): Promise<UnlistenFn>;
}

function voidCommand<T>(promise: Promise<T>): Promise<void> {
  return promise.then(() => undefined);
}

export const tauriIpc: RelayIpc = {
  appInfo: () => commands.appInfo(),
  codexProbe: () => commands.codexProbe(),
  codexDefaults: (projectId) => commands.codexDefaults(projectId),

  projectsList: () => commands.projectsList(),
  projectsAdd: (path) => commands.projectsAdd(path),
  projectsRename: (projectId, displayName) =>
    commands.projectsRename(projectId, displayName),
  projectsRemove: (projectId) => voidCommand(commands.projectsRemove(projectId)),

  sessionsList: (projectId, includeArchived = false) =>
    commands.sessionsList(projectId, includeArchived),
  draftsGet: (projectId) => commands.draftsGet(projectId),
  draftsSave: (projectId, text, attachments, options) =>
    commands.draftsSave(projectId, text, attachments, options),
  draftsClear: (projectId) => voidCommand(commands.draftsClear(projectId)),

  threadOpen: (threadId) => commands.threadOpen(threadId),
  threadReadArchived: (threadId) => commands.threadReadArchived(threadId),
  threadStart: (projectId, text, attachments, options) =>
    commands.threadStart(projectId, text, attachments, options),
  threadResync: (threadId) => commands.threadResync(threadId),
  threadSend: (threadId, text, attachments) =>
    commands.threadSend(threadId, text, attachments),
  threadSteer: (threadId, text, attachments, expectedTurnId) =>
    voidCommand(commands.threadSteer(threadId, text, attachments, expectedTurnId)),
  threadQueueAdd: (threadId, text, attachments, expectedTurnId) =>
    commands.threadQueueAdd(threadId, text, attachments, expectedTurnId),
  threadQueueRemove: (threadId, itemId) =>
    voidCommand(commands.threadQueueRemove(threadId, itemId)),
  threadInterrupt: (threadId) => voidCommand(commands.threadInterrupt(threadId)),
  threadSetOptions: (threadId, options) =>
    commands.threadSetOptions(threadId, options),
  threadRename: (threadId, name) => voidCommand(commands.threadRename(threadId, name)),
  threadArchive: (threadId) => voidCommand(commands.threadArchive(threadId)),
  threadUnarchive: (threadId) => voidCommand(commands.threadUnarchive(threadId)),
  threadCleanupMissing: (threadId) => voidCommand(commands.threadCleanupMissing(threadId)),
  threadDelete: (threadId) => voidCommand(commands.threadDelete(threadId)),
  threadFork: (threadId) => commands.threadFork(threadId),
  threadCompact: (threadId) => voidCommand(commands.threadCompact(threadId)),
  threadSetGoal: (threadId, objective) => commands.threadSetGoal(threadId, objective),
  threadClearGoal: (threadId) => voidCommand(commands.threadClearGoal(threadId)),
  subagentOpen: (parentThreadId, childThreadId) =>
    commands.subagentOpen(parentThreadId, childThreadId),

  pendingRespond: (threadId, requestId, response) =>
    voidCommand(commands.pendingRespond(threadId, requestId, response)),

  modelsList: () => commands.modelsList(),
  collaborationModesList: () => commands.collaborationModesList(),
  filesSearch: (projectId, query) => commands.filesSearch(projectId, query),

  settingsGet: () => commands.settingsGet(),
  settingsUpdate: (update) => commands.settingsUpdate(update),

  attachmentSave: (fileName, bytesBase64) =>
    commands.attachmentSave(fileName, bytesBase64),
  dialogPickDirectory: () => commands.dialogPickDirectory(),
  dialogPickImage: () => commands.dialogPickImage(),
  shellOpenPath: (path) => voidCommand(commands.shellOpenPath(path)),
  shellOpenUrl: (url) => voidCommand(commands.shellOpenUrl(url)),
  updaterCheck: () => commands.updaterCheck(),
  updaterInstall: (confirmRunning) =>
    voidCommand(commands.updaterInstall(confirmRunning)),
  appSetActiveThread: (threadId) => commands.appSetActiveThread(threadId),
  appConfirmQuit: () => voidCommand(commands.appConfirmQuit()),

  subscribe: (handler) =>
    events.coreEvent.listen((event) => handler(event.payload)),
  subscribeQuitRequested: (handler) =>
    listen("app://quit-requested", () => handler()),
  subscribeOpenThread: (handler) =>
    listen<{ threadId: string }>("app://open-thread", (event) =>
      handler(event.payload.threadId),
    ),
};

export const ipc: RelayIpc = tauriIpc;
