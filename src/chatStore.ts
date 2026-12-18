import { apply, blank, opensNewChat, start, withProviders, type Chat } from './chats.ts'
import { restore, type ChatIndex } from './chatIndex.ts'
import type { HistoryPage, Problem, Provider, Settings, ThreadPage, TurnEvent } from './desktop.ts'
import { prepend, reconcile } from './history.ts'

export type Destination =
  | { kind: 'workspace'; workspaceId: string }
  | { kind: 'new'; workspaceId: string }
  | { kind: 'chat'; chat: Pick<Chat, 'id' | 'workspaceId'> }

type State = { settings?: Settings; chats: Chat[]; active?: number; nextId: number }
export const initial: State = { chats: [], nextId: 1 }

type Action =
  | { type: 'restore'; settings: Settings; index: ChatIndex }
  | { type: 'focus'; settings: Settings; destination?: Destination }
  | { type: 'settings'; settings: Settings }
  | { type: 'provider'; provider: Provider }
  | { type: 'edit'; patch: Partial<Pick<Chat, 'draft' | 'model'>> }
  | { type: 'send'; id: number; attempt: number; text: string }
  | { type: 'stop'; id: number; attempt: number }
  | { type: 'event'; id: number; attempt: number; event: TurnEvent }
  | { type: 'disconnected' }
  | { type: 'discover'; page: ThreadPage }
  | { type: 'history'; id: number; page: HistoryPage; cursor?: string }
  | { type: 'historyError'; id: number; error?: Problem }

function configure(state: State, settings: Settings): State {
  if (state.settings === settings) return state
  return { ...state, settings, chats: state.chats.map(c => withProviders(c, settings.providers)) }
}

function create(state: State, workspaceId: string, provider = state.settings?.providers[0]): State {
  const chat = blank(state.nextId, workspaceId, provider)
  return { ...state, active: chat.id, chats: [chat, ...state.chats], nextId: chat.id + 1 }
}

function focus(state: State, destination?: Destination): State {
  const workspaceId = state.settings?.selected
  if (!workspaceId || !state.settings?.workspaces.some(w => w.id === workspaceId)) return state
  if (destination?.kind === 'new') return create(state, workspaceId)
  const id = destination?.kind === 'chat' ? destination.chat.id : undefined
  const chat = state.chats.find(c => c.workspaceId === workspaceId && (id === undefined || c.id === id))
  return chat ? { ...state, active: chat.id } : create(state, workspaceId)
}

// Discovery can overlap a send or repeat a thread across pages. The local
// selection and draft always win, even if the default provider has changed.
function discover(state: State, page: ThreadPage): State {
  const known = new Set(state.chats.map(c => c.threadId))
  const extra: Chat[] = []
  let nextId = state.nextId
  for (const thread of page.threads) {
    if (!thread.preview || known.has(thread.threadId)) continue
    const workspace = state.settings?.workspaces.find(w => w.path === thread.cwd)
    if (!workspace) continue
    known.add(thread.threadId)
    extra.push(restore({ id: nextId++, workspaceId: workspace.id, threadId: thread.threadId,
      providerId: thread.providerId, model: thread.model, title: thread.preview, draft: '' }))
  }
  return extra.length ? { ...state, chats: [...state.chats, ...extra], nextId } : state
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
    case 'restore': {
      const { index, settings } = action
      const chats = index.chats.map(restore)
      const nextId = chats.reduce((next, c) => Math.max(next, c.id + 1), 1)
      const saved = configure({ chats, nextId }, settings)
      const chat = chats.find(c => c.id === index.active && c.workspaceId === settings.selected)
      return focus(saved, chat && { kind: 'chat', chat })
    }
    case 'focus':
      return focus(configure(state, action.settings), action.destination)
    case 'settings':
      return configure(state, action.settings)
    case 'provider': {
      const chat = state.chats.find(c => c.id === state.active)
      const { provider } = action
      if (!chat || chat.providerId === provider.id) return state
      if (opensNewChat(chat)) return create(state, chat.workspaceId, provider)
      return change(chat.id, c => ({ ...c, providerId: provider.id, model: provider.models[0], error: undefined }))
    }
    case 'edit':
      return change(state.active, c => c.pending !== undefined ? c : {
        ...c, ...action.patch, error: undefined,
        draftRestored: action.patch.draft === undefined ? c.draftRestored : undefined,
      })
    case 'send':
      return change(action.id, c => start({ ...c, draft: action.text }, action.attempt))
    case 'stop':
      return change(action.id, c => c.pending === action.attempt ? { ...c, stopping: true, stopFailed: false } : c)
    case 'event':
      return change(action.id, c => apply(c, action.attempt, action.event))
    case 'disconnected':
      return { ...state, chats: state.chats.map(c => c.pending === undefined ? c :
        apply(c, c.pending, { type: 'failed', reason: 'offline' })) }
    case 'discover':
      return discover(state, action.page)
    case 'history':
      return change(action.id, c => {
        if (action.cursor) return c.olderCursor === action.cursor ? prepend(c, action.page) : c
        return c.needsHistory ? reconcile(c, action.page) : c
      })
    case 'historyError':
      return change(action.id, c => c.needsHistory ? { ...c, historyError: action.error } : c)
  }
}
