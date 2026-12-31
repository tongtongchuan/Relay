import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview, type DragDropEvent } from "@tauri-apps/api/webview";

import { commands, events } from "./bindings";

import type {
  Inspection, InspectionResult,
  AppInfo,
  AppSettings,
  Attachment,
  AttachmentBatch, AttachmentSource, ImagePreview,
  CodexDefaults,
  CodexProbe,
  CollaborationModeInfo,
  CoreEvent,
  ConversationTarget,
  SessionScope,
  SidebarChange,
  Session,
  SessionLocation,
  Draft,
  DraftInput,
  ExportOptions,
  FileSearchResult,
  FindPage, SearchAction, SearchRequest, SearchPage,
  ForkPoint,
  ModelInfo,
  PendingResponse,
  Project,
  ProjectAddResult,
  QueuedMessage,
  DeliveryIntent,
  DeliveryReceipt, QueueContext, ReceiptAction, ReceiptOutcome,
  ReadingState,
  ReferenceSnapshot,
  ProjectSettingsUpdate,
  SendOutcome,
  SessionSummary,
  SettingsUpdate,
  ThreadGoal,
  ThreadOptions,
  ThreadOptionsUpdate,
  ThreadSnapshot,
  TimelineHistory,
  UpdateCheckResult,
} from "./types";

export interface RelayIpc {
  appInfo(): Promise<AppInfo>;
  codexProbe(): Promise<CodexProbe>;
  codexDefaults(target: ConversationTarget): Promise<CodexDefaults>;

  projectsList(): Promise<Project[]>;
  projectsAdd(path: string, restoreProjectId: number | null): Promise<ProjectAddResult>;
  projectsUpdateSettings(update: ProjectSettingsUpdate): Promise<Project>;
  projectsRename(projectId: number, displayName: string): Promise<Project>;
  projectsRemove(projectId: number): Promise<void>;

  sessionsGet(threadId: string): Promise<Session>;
  resolveTarget(target: ConversationTarget): Promise<SessionLocation | null>;
  sessionsList(scope: SessionScope, includeArchived?: boolean): Promise<SessionSummary[]>;
  threadUnsent(threadId: string): Promise<[Draft[], QueuedMessage[]]>;
  recoverUnsent(threadId: string): Promise<ConversationTarget>;
  draftsListTargets(): Promise<ConversationTarget[]>;
  readingSave(threadId: string, reading: ReadingState): Promise<void>;
  draftsHold(target: ConversationTarget, revision: number): Promise<void>;
  draftsHeld(target: ConversationTarget): Promise<Draft[]>;
  draftsDiscardHeld(target: ConversationTarget, revision: number): Promise<void>;
  draftsGet(target: ConversationTarget): Promise<Draft | null>;
  draftsSave(target: ConversationTarget, input: DraftInput): Promise<Draft>;
  draftsClear(target: ConversationTarget): Promise<void>;

  threadOpen(threadId: string): Promise<ThreadSnapshot>;
  referenceMessages(threadId: string): Promise<ReferenceSnapshot[]>;
  referencePreview(input: DraftInput): Promise<string>;
  referenceLinks(threadId: string, clientId: string, text: string): Promise<ReferenceSnapshot[]>;
  threadHistory(threadId: string): Promise<TimelineHistory>;
  threadFind(threadId: string, query: string, offset: number, includeTools: boolean): Promise<FindPage>;
  searchConversations(request: SearchRequest): Promise<SearchPage>;
  searchIndex(action: SearchAction): Promise<void>;
  threadReadArchived(threadId: string): Promise<TimelineHistory>;
  threadExport(threadId: string, options: ExportOptions): Promise<boolean>;
  threadStart(target: ConversationTarget, input: DraftInput, revision: number): Promise<ThreadSnapshot>;
  threadResync(threadId: string): Promise<ThreadSnapshot>;
  threadSubmitDraft(threadId: string, revision: number, intent: DeliveryIntent): Promise<SendOutcome>;
  deliveryReceipts(target: ConversationTarget): Promise<DeliveryReceipt[]>;
  deliveryResolve(clientId: string, action: ReceiptAction): Promise<ReceiptOutcome>;
  threadQueuePause(threadId: string): Promise<void>;
  threadQueueResume(threadId: string, confirmed?: QueueContext): Promise<void>;
  threadQueueRemove(threadId: string, itemId: number): Promise<void>;
  threadInterrupt(threadId: string): Promise<void>;
  threadSetOptions(threadId: string, options: ThreadOptions): Promise<ThreadOptionsUpdate>;
  threadRename(threadId: string, name: string): Promise<void>;
  sidebarChange(change: SidebarChange): Promise<void>;
  threadArchive(threadId: string): Promise<Session>;
  threadUnarchive(threadId: string): Promise<Session>;
  threadCleanupMissing(threadId: string): Promise<void>;
  threadDelete(threadId: string, options: { trashPath?: string; onlyIfIdle?: boolean }): Promise<string | null>;
  trashCandidate(threadId: string): Promise<string | null>;
  directoryRelocate(target: ConversationTarget, path: string, submissionId?: string): Promise<void>;
  threadFork(threadId: string, point?: ForkPoint): Promise<ThreadSnapshot>;
  threadSetGoal(threadId: string, objective: string): Promise<ThreadGoal | null>;
  threadSetGoalPaused(threadId: string, paused: boolean): Promise<void>;
  threadClearGoal(threadId: string): Promise<void>;
  subagentOpen(parentThreadId: string, childThreadId: string): Promise<ThreadSnapshot>;

  pendingRespond(threadId: string, requestId: string, response: PendingResponse): Promise<void>;

  modelsList(): Promise<ModelInfo[]>;
  collaborationModesList(): Promise<CollaborationModeInfo[]>;
  composerInspect(target: ConversationTarget, query: Inspection): Promise<InspectionResult>;
  filesSearch(target: ConversationTarget, query: string): Promise<FileSearchResult[]>;

  settingsGet(): Promise<AppSettings>;
  settingsUpdate(update: SettingsUpdate): Promise<AppSettings>;

  attachmentSave(fileName: string, bytesBase64: string): Promise<Attachment>;
  dialogPickDirectory(): Promise<string | null>;
  attachmentAdd(source: AttachmentSource, allowImages: boolean): Promise<AttachmentBatch>;
  subscribeFileDrop(handler: (event: DragDropEvent) => void): Promise<UnlistenFn>;
  imagePreview(target: ConversationTarget, path: string, confirmedPath: string | null): Promise<ImagePreview>;
  shellOpenFile(target: ConversationTarget, path: string, line: number | null): Promise<void>;
  shellOpenPath(target: ConversationTarget): Promise<void>;
  shellOpenUrl(url: string): Promise<void>;
  updaterCheck(): Promise<UpdateCheckResult>;
  updaterInstall(confirmRunning: boolean): Promise<void>;
  appSetActiveThread(threadId: string | null): Promise<void>;
  appHasQueue(): Promise<boolean>;
  appRestart(confirmed: boolean): Promise<boolean>;
  localMessages(threadId: string, offset: number): Promise<string[]>;
  appConfirmQuit(confirmed?: boolean): Promise<void>;

  subscribe(handler: (event: CoreEvent) => void): Promise<UnlistenFn>;
  subscribeHiding(handler: () => void): Promise<UnlistenFn>;
  subscribeQuitRequested(handler: (running?: boolean) => void): Promise<UnlistenFn>;
  subscribeOpenThread(handler: (threadId: string) => void): Promise<UnlistenFn>;
}

function voidCommand<T>(promise: Promise<T>): Promise<void> {
  return promise.then(() => undefined);
}

export const tauriIpc: RelayIpc = {
  appInfo: () => commands.appInfo(),
  codexProbe: () => commands.codexProbe(),
  codexDefaults: (target) => commands.codexDefaults(target),

  projectsList: () => commands.projectsList(),
  projectsAdd: (path, restoreProjectId) => commands.projectsAdd(path, restoreProjectId),
  projectsUpdateSettings: (update) => commands.projectsUpdateSettings(update),
  projectsRename: (projectId, displayName) =>
    commands.projectsRename(projectId, displayName),
  projectsRemove: (projectId) => voidCommand(commands.projectsRemove(projectId)),

  sessionsGet: (threadId) => commands.sessionsGet(threadId),
  resolveTarget: (target) => commands.resolveTarget(target),
  sessionsList: (scope, includeArchived = false) =>
    commands.sessionsList(scope, includeArchived),
  threadUnsent: (threadId) => commands.threadUnsent(threadId),
  recoverUnsent: (threadId) => commands.recoverUnsent(threadId),
  draftsListTargets: () => commands.draftsListTargets(),
  readingSave: (id, reading) => voidCommand(commands.readingSave(id, reading)),
  draftsHold: (target, revision) => voidCommand(commands.draftsHold(target, revision)),
  draftsHeld: (target) => commands.draftsHeld(target),
  draftsDiscardHeld: (target, revision) => voidCommand(commands.draftsDiscardHeld(target, revision)),
  draftsGet: (target) => commands.draftsGet(target),
  draftsSave: (target, input) => commands.draftsSave(target, input),
  draftsClear: (target) => voidCommand(commands.draftsClear(target)),

  threadOpen: (threadId) => commands.threadOpen(threadId),
  referenceMessages: (threadId) => commands.referenceMessages(threadId),
  referencePreview: (input) => commands.referencePreview(input),
  referenceLinks: (threadId, clientId, text) => commands.referenceLinks(threadId, clientId, text),
  threadHistory: (threadId) => commands.threadHistory(threadId),
  threadFind: (threadId, query, offset, includeTools) => commands.threadFind(threadId, query, offset, includeTools),
  searchConversations: (request) => commands.searchConversations(request),
  searchIndex: (action) => voidCommand(commands.searchIndex(action)),
  threadReadArchived: (threadId) => commands.threadReadArchived(threadId),
  threadExport: (threadId, options) => commands.threadExport(threadId, options),
  threadStart: (target, input, revision) => commands.threadStart(target, input, revision),
  threadResync: (threadId) => commands.threadResync(threadId),
  threadSubmitDraft: (id, revision, intent) => commands.threadSubmitDraft(id, revision, intent),
  deliveryReceipts: (target) => commands.deliveryReceipts(target),
  deliveryResolve: (clientId, action) => commands.deliveryResolve(clientId, action),
  threadQueuePause: (threadId) => voidCommand(commands.threadQueuePause(threadId)),
  threadQueueResume: (threadId, confirmed) => voidCommand(commands.threadQueueResume(threadId, confirmed ?? null)),
  threadQueueRemove: (threadId, itemId) =>
    voidCommand(commands.threadQueueRemove(threadId, itemId)),
  threadInterrupt: (threadId) => voidCommand(commands.threadInterrupt(threadId)),
  threadSetOptions: (threadId, options) =>
    commands.threadSetOptions(threadId, options),
  threadRename: (threadId, name) => voidCommand(commands.threadRename(threadId, name)),
  sidebarChange: (change) => voidCommand(commands.sidebarChange(change)),
  threadArchive: (threadId) => commands.threadArchive(threadId),
  threadUnarchive: (threadId) => commands.threadUnarchive(threadId),
  threadCleanupMissing: (threadId) => voidCommand(commands.threadCleanupMissing(threadId)),
  threadDelete: (threadId, { trashPath, onlyIfIdle }) => commands.threadDelete(threadId, trashPath ?? null, !!onlyIfIdle),
  trashCandidate: (threadId) => commands.trashCandidate(threadId),
  directoryRelocate: (target, path, submissionId) => voidCommand(commands.directoryRelocate(target, path, submissionId ?? null)),
  threadFork: (threadId, point) => commands.threadFork(threadId, point ?? null),
  threadSetGoal: (threadId, objective) => commands.threadSetGoal(threadId, objective),
  threadSetGoalPaused: (threadId, paused) => voidCommand(commands.threadSetGoalPaused(threadId, paused)),
  threadClearGoal: (threadId) => voidCommand(commands.threadClearGoal(threadId)),
  subagentOpen: (parentThreadId, childThreadId) =>
    commands.subagentOpen(parentThreadId, childThreadId),

  pendingRespond: (threadId, requestId, response) =>
    voidCommand(commands.pendingRespond(threadId, requestId, response)),

  modelsList: () => commands.modelsList(),
  collaborationModesList: () => commands.collaborationModesList(),
  composerInspect: (target, query) => commands.composerInspect(target, query),
  filesSearch: (target, query) => commands.filesSearch(target, query),

  settingsGet: () => commands.settingsGet(),
  settingsUpdate: (update) => commands.settingsUpdate(update),

  attachmentSave: (fileName, bytesBase64) =>
    commands.attachmentSave(fileName, bytesBase64),
  dialogPickDirectory: () => commands.dialogPickDirectory(),
  attachmentAdd: (source, allowImages) => commands.attachmentAdd(source, allowImages),
  subscribeFileDrop: async (handler) => getCurrentWebview().onDragDropEvent(({ payload }) => handler(payload)),
  imagePreview: (target, path, confirmedPath) => commands.imagePreview(target, path, confirmedPath),
  shellOpenFile: (target, path, line) => voidCommand(commands.shellOpenFile(target, path, line)),
  shellOpenPath: (target) => voidCommand(commands.shellOpenPath(target)),
  shellOpenUrl: (url) => voidCommand(commands.shellOpenUrl(url)),
  updaterCheck: () => commands.updaterCheck(),
  updaterInstall: (confirmRunning) =>
    voidCommand(commands.updaterInstall(confirmRunning)),
  appSetActiveThread: (threadId) => commands.appSetActiveThread(threadId),
  appHasQueue: () => commands.appHasQueue(),
  appRestart: (confirmed) => commands.appRestart(confirmed),
  localMessages: (id, offset) => commands.localMessages(id, offset),
  appConfirmQuit: (confirmed = true) => voidCommand(commands.appConfirmQuit(confirmed)),

  subscribe: (handler) =>
    events.coreEvent.listen((event) => handler(event.payload)),
  subscribeHiding: (handler) => listen("app://hiding", handler),
  subscribeQuitRequested: (handler) =>
    listen<boolean>("app://quit-requested", (event) => handler(event.payload)),
  subscribeOpenThread: (handler) =>
    listen<{ threadId: string }>("app://open-thread", (event) =>
      handler(event.payload.threadId),
    ),
};

export const ipc: RelayIpc = tauriIpc;
