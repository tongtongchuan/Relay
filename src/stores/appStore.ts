import { create } from "zustand";

import type { AppInfo, AppSettings, SidebarLayout, CodexProbe, ReadingState, UpdateCheckResult } from "../lib/ipc";
import { captureDestination, destinationFor, canReuseVisit, type Destination, type Direction } from "./navigation";

export type ToastTone = "info" | "success" | "error";

export interface ToastMessage {
  id: number;
  message: string;
  tone: ToastTone;
}

export interface ActiveSubagentRef {
  parentThreadId: string;
  childThreadId: string;
}

export type QuitPromptAction = "quit" | "update" | "restart";

interface AppStoreState {
  settings: AppSettings | null;
  codexProbe: CodexProbe | null;
  appInfo: AppInfo | null;
  availableUpdate: UpdateCheckResult | null;
  navigationRevision: number;
  destination: Destination | null;
  back: Destination[];
  forward: Destination[];
  readings: Record<string, ReadingState>;
  navigate: (target: Destination, mode?: Direction | "push" | "replace") => void;
  forget: (matches: (target: Destination) => boolean) => void;
  activeProjectId: number | null;
  activeThreadId: string | null;
  activeSubagent: ActiveSubagentRef | null;
  subagentStack: ActiveSubagentRef[];
  sidebarVisible: boolean;
  searchOpen: boolean;
  findRequest: number;
  setSearchOpen: (open: boolean) => void;
  setFindOpen: (open: boolean) => void;
  settingsOpen: boolean;
  quitPromptOpen: boolean;
  quitPromptAction: QuitPromptAction;
  filterText: string;
  sidebarLayout: SidebarLayout;
  unreadThreads: Record<string, boolean>;
  drafts: Record<string, boolean>;
  submittingTargets: ReadonlySet<string>;
  setDraftPresent: (key: string, present: boolean) => void;
  toast: ToastMessage | null;

  setSettings: (settings: AppSettings) => void;
  setCodexProbe: (probe: CodexProbe) => void;
  setAppInfo: (info: AppInfo) => void;
  setAvailableUpdate: (update: UpdateCheckResult | null) => void;
  setActiveProjectId: (projectId: number | null) => void;
  setActiveThreadId: (threadId: string | null, projectId?: number | null) => void;
  selectProject: (projectId: number) => void;
  selectThread: (threadId: string) => void;
  openSubagent: (parentThreadId: string, childThreadId: string) => void;
  closeSubagent: () => void;
  setSidebarVisible: (visible: boolean) => void;
  toggleSidebar: () => void;
  setSettingsOpen: (open: boolean) => void;
  setQuitPromptOpen: (open: boolean) => void;
  setQuitPromptAction: (action: QuitPromptAction) => void;
  setFilterText: (filterText: string) => void;
  setSidebarLayout: (layout: SidebarLayout) => void;
  showToast: (message: string, tone?: ToastTone, durationMs?: number) => void;
  clearToast: () => void;
  reset: () => void;
}

let toastCounter = 0;
let toastTimer: ReturnType<typeof setTimeout> | null = null;

const initialAppState = {
  settings: null as AppSettings | null,
  codexProbe: null as CodexProbe | null,
  appInfo: null as AppInfo | null,
  availableUpdate: null as UpdateCheckResult | null,
  navigationRevision: 0,
  destination: null as Destination | null,
  back: [] as Destination[],
  forward: [] as Destination[],
  readings: {} as Record<string, ReadingState>,
  activeProjectId: null as number | null,
  activeThreadId: null as string | null,
  activeSubagent: null as ActiveSubagentRef | null,
  subagentStack: [] as ActiveSubagentRef[],
  sidebarVisible: true,
  searchOpen: false,
  findRequest: 0,
  settingsOpen: false,
  quitPromptOpen: false,
  quitPromptAction: "quit" as QuitPromptAction,
  filterText: "",
  sidebarLayout: {
    width: 272, pinnedCollapsed: false, projectsCollapsed: false, independentCollapsed: false,
    collapsedProjects: [], expandedProjects: [],
  } as SidebarLayout,
  drafts: {} as Record<string, boolean>,
  submittingTargets: new Set<string>(),
  unreadThreads: {} as Record<string, boolean>,
  toast: null as ToastMessage | null,
};

export const useAppStore = create<AppStoreState>((set, get) => ({
  ...initialAppState,

  setSettings: (settings) =>
    set({
      settings,
      sidebarVisible: settings.sidebarVisible,
      // A queued settings response can predate the latest drag or disclosure.
      sidebarLayout: get().settings ? get().sidebarLayout : settings.sidebarLayout,
    }),

  setCodexProbe: (codexProbe) => set({ codexProbe }),
  setAppInfo: (appInfo) => set({ appInfo }),
  setAvailableUpdate: (availableUpdate) => set({ availableUpdate }),

  navigate: (destination, mode = "push") => set((state) => {
    const current = state.destination && captureDestination(state.destination, state.readings);
    const { back, forward } = state;
    const previous = back.at(-1);
    const replacingPrevious = mode === "replace" && previous && canReuseVisit(previous, destination);
    const push = current && mode === "push" && !canReuseVisit(current, destination);
    return {
      destination,
      findRequest: 0,
      navigationRevision: state.navigationRevision + 1,
      activeProjectId: "projectId" in destination ? destination.projectId : null,
      activeThreadId: "threadId" in destination ? destination.threadId : null,
      activeSubagent: null,
      subagentStack: [],
      back: mode === "back" || replacingPrevious ? back.slice(0, -1)
        : current && (mode === "forward" || push) ? [...back, current] : back,
      forward: mode === "forward" ? forward.slice(0, -1)
        : current && mode === "back" ? [...forward, current] : push ? [] : forward,
    };
  }),

  forget: (matches) => set((state) => ({
    back: state.back.filter((entry) => !matches(entry)),
    forward: state.forward.filter((entry) => !matches(entry)),
  })),

  setActiveProjectId: (projectId) => get().navigate(destinationFor(projectId, null)),

  setActiveThreadId: (threadId, projectId = get().activeProjectId) =>
    get().navigate(destinationFor(projectId, threadId)),

  selectProject: (projectId) => get().setActiveProjectId(projectId),

  selectThread: (threadId) => get().setActiveThreadId(threadId),

  openSubagent: (parentThreadId, childThreadId) =>
    set((state) => {
      const next = { parentThreadId, childThreadId };
      const nested = state.activeSubagent?.childThreadId === parentThreadId;
      const stack = nested
        ? [...state.subagentStack, next]
        : [next];
      return { navigationRevision: state.navigationRevision + 1, activeSubagent: next, subagentStack: stack };
    }),

  closeSubagent: () =>
    set((state) => {
      if (state.subagentStack.length <= 1) {
        return { navigationRevision: state.navigationRevision + 1, activeSubagent: null, subagentStack: [] };
      }
      const stack = state.subagentStack.slice(0, -1);
      return { navigationRevision: state.navigationRevision + 1, activeSubagent: stack[stack.length - 1] ?? null, subagentStack: stack };
    }),

  setSidebarVisible: (sidebarVisible) => set({ sidebarVisible }),

  toggleSidebar: () => set((state) => ({ sidebarVisible: !state.sidebarVisible })),

  setSearchOpen: (searchOpen) => set({ searchOpen }),
  setFindOpen: (open) => set((state) => ({ findRequest: open ? state.findRequest + 1 : 0 })),

  setSettingsOpen: (settingsOpen) => set({ settingsOpen }),
  setQuitPromptOpen: (quitPromptOpen) =>
    set((state) => ({
      quitPromptOpen,
      quitPromptAction: quitPromptOpen ? state.quitPromptAction : "quit",
    })),
  setQuitPromptAction: (quitPromptAction) => set({ quitPromptAction }),
  setFilterText: (filterText) => set({ filterText }),

  setSidebarLayout: (sidebarLayout) => set({ sidebarLayout }),

  setDraftPresent: (key, present) => {
    if (get().drafts[key] !== present) set((state) => ({ drafts: { ...state.drafts, [key]: present } }));
  },

  showToast: (message, tone = "info", durationMs = 3600) => {
    const id = ++toastCounter;
    if (toastTimer) clearTimeout(toastTimer);
    set({ toast: { id, message, tone } });
    toastTimer = setTimeout(() => {
      if (get().toast?.id === id) {
        set({ toast: null });
      }
    }, durationMs);
  },

  clearToast: () => {
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = null;
    set({ toast: null });
  },

  reset: () => {
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = null;
    set({ ...initialAppState });
  },
}));
