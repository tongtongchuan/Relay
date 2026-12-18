import { apply, blank, edit, opensNewChat, requestStop, start, withProviders, type Chat, type DraftEdit } from './chats.ts'
import { fromThread, restore, type ChatIndex } from './chatIndex.ts'
import type { HistoryPage, Problem, Provider, Settings, ThreadPage, TurnEvent } from './desktop.ts'
import { prepend } from './history.ts'
import { summarize, type SummaryResult } from './sidebar.ts'

export type State = { settings?: Settings; chats: Chat[]; active?: number; nextId: number }
export const initial: State = { chats: [], nextId: 1 }

export type Destination =
  | { kind: 'workspace'; workspaceId: string }
  | { kind: 'new'; workspaceId: string }
  | { kind: 'chat'; chat: Pick<Chat, 'id' | 'workspaceId'> }

export type OpenTarget = Destination | { kind: 'restore'; index: ChatIndex } | { kind: 'pick' }

export type Action =
  | { type: 'open'; settings: Settings; target: OpenTarget }
  | { type: 'settings'; settings: Settings }
  | { type: 'provider'; provider: Provider }
  | { type: 'attaching'; id: number }
  | { type: 'attached'; id: number; images: string[]; error?: Problem }
  | { type: 'edit'; patch: DraftEdit }
  | { type: 'send'; id: number; attempt: number; text: string; images?: string[] }
  | { type: 'stop'; id: number; attempt: number }
  | { type: 'event'; id: number; attempt: number; event: TurnEvent }
  | { type: 'disconnected' }
  | { type: 'discover'; page: ThreadPage }
  | { type: 'summary'; id: number; result: SummaryResult }
  | { type: 'history'; id: number; change: (chat: Chat) => Chat }
  | { type: 'older'; id: number; page: HistoryPage; cursor: string }

function configure(state: State, settings: Settings): State {
  if (state.settings === settings) return state
  return { ...state, settings, chats: state.chats.map(c => withProviders(c, settings.providers)) }
}

function create(state: State, workspaceId: string, provider = state.settings?.providers[0]): State {
  const chat = blank(state.nextId, workspaceId, provider)
  return { ...state, active: chat.id, chats: [chat, ...state.chats], nextId: chat.id + 1 }
}

// Discovery can overlap a send or repeat a thread across pages. The local
// selection and draft always win, even if the default provider has changed.
function discover(state: State, page: ThreadPage): State {
  const known = new Map(state.chats.map((c, index) => [c.threadId, index]))
  const chats = state.chats.slice()
  let nextId = state.nextId
  for (const thread of page.threads) {
    const index = known.get(thread.threadId)
    if (index !== undefined) {
      // A restored outcome can predate live activity. A local turn or a
      // foreground history read already has its own source of progress.
      const chat = chats[index]
      if (thread.activity && chat.id !== state.active && chat.sync.kind === 'history'
          && chat.sync.activity !== thread.activity) {
        chats[index] = { ...chat, sync: { kind: 'history', activity: thread.activity } }
      }
      continue
    }
    if (!thread.preview) continue
    const workspace = state.settings?.workspaces.find(w => w.path === thread.cwd)
    if (!workspace) continue
    known.set(thread.threadId, chats.length)
    chats.push(fromThread(nextId++, workspace.id, thread))
  }
  return chats.some((chat, index) => chat !== state.chats[index]) ? { ...state, chats, nextId } : state
}

export function reduceChats(state: State, action: Action): State {
  function change(id: number | undefined, update: (chat: Chat) => Chat): State {
    const index = state.chats.findIndex(c => c.id === id)
    if (index < 0) return state
    const chat = update(state.chats[index])
    if (chat === state.chats[index]) return state
    const chats = state.chats.slice()
    chats[index] = chat
    return { ...state, chats }
  }

  switch (action.type) {
    case 'open': {
      const { target, settings } = action
      let current = state
      if (target.kind === 'restore') {
        const chats = target.index.chats.map(restore)
        current = { chats, nextId: chats.reduce((next, c) => Math.max(next, c.id + 1), 1) }
      }
      const saved = configure(current, settings)
      if (!settings.selected) return saved
      if (target.kind === 'new') return create(saved, settings.selected)
      const id = target.kind === 'chat' ? target.chat.id : target.kind === 'restore' ? target.index.active : undefined
      const local = saved.chats.filter(c => c.workspaceId === settings.selected)
      const chat = local.find(c => c.id === id) ?? local[0]
      return chat ? { ...saved, active: chat.id } : create(saved, settings.selected)
    }
    case 'settings':
      return configure(state, action.settings)
    case 'provider': {
      const chat = state.chats.find(c => c.id === state.active)
      const { provider } = action
      if (!chat || chat.providerId === provider.id) return state
      if (opensNewChat(chat)) return create(state, chat.workspaceId, provider)
      return change(chat.id, c => ({ ...c, providerId: provider.id, model: provider.models[0], error: undefined }))
    }
    case 'attaching':
      return change(action.id, c => ({ ...c, pendingImages: true, error: undefined }))
    case 'attached':
      return change(action.id, c => ({ ...c, pendingImages: false, draftRestored: undefined,
        error: action.error, images: [...c.images ?? [], ...action.images] }))
    case 'edit':
      return change(state.active, c => edit(c, action.patch))
    case 'send':
      return change(action.id, c => start({ ...c, draft: action.text, images: action.images }, action.attempt))
    case 'stop':
      return change(action.id, c => requestStop(c, action.attempt))
    case 'event':
      return change(action.id, c => apply(c, action.attempt, action.event))
    case 'disconnected':
      return { ...state, chats: state.chats.map(c => {
        const chat = c.sync.kind === 'turn' ? apply(c, c.sync.attempt, { type: 'failed', reason: 'offline' }) : c
        return chat.policy ? { ...chat, policy: undefined } : chat
      }) }
    case 'discover':
      return discover(state, action.page)
    case 'summary':
      return action.id === state.active ? state : change(action.id, c => summarize(c, action.result))
    case 'older':
      return change(action.id, c => c.olderCursor === action.cursor ? prepend(c, action.page) : c)
    case 'history':
      if (action.id !== state.active) return state
      return change(action.id, c => c.sync.kind === 'history' ? action.change(c) : c)
  }
}
