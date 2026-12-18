import type { Activity, Message, Outcome, Problem, Provider, TurnEvent, Workspace } from './desktop.ts'

export type Exchange = {
  turnId?: string
  text: string
  items: Message[]
  error?: Problem
  stopped?: boolean
}

export type Recovery = Pick<Exchange, 'turnId' | 'text' | 'items'> & { previousId?: string }

// A chat cannot accept a turn while its history still needs reconciliation.
type Sync =
  | { kind: 'ready' }
  | { kind: 'history'; error?: Problem; activity?: Activity | 'unconfirmed' }
  | { kind: 'turn'; attempt: number; waiting?: boolean; stop?: 'requested' | 'failed' }

export type Chat = {
  id: number
  workspaceId: string
  providerId?: string
  model?: string
  threadId?: string
  draft: string
  draftRestored?: boolean
  title: string
  outcome?: Outcome
  recovery?: Recovery
  fragments?: Record<string, Message[]>
  exchanges: Exchange[]
  sync: Sync
  error?: Problem
  olderCursor?: string
}

export function blank(id: number, workspaceId: string, provider?: Provider): Chat {
  return { id, workspaceId, providerId: provider?.id, model: provider?.models[0], draft: '', title: '', exchanges: [], sync: { kind: 'ready' } }
}

export function folderName(workspace: Workspace) {
  return workspace.path.split(/[\\/]/).at(-1) || workspace.path
}

export function selection(chat: Chat, providers: Provider[]) {
  const provider = providers.find(p => p.id === chat.providerId)
  const model = chat.model && provider?.models.includes(chat.model) ? chat.model : undefined
  return { provider, model }
}

function hasText(chat: Chat) {
  return chat.draft.trim().length > 0
}

export function opensNewChat(chat: Chat) {
  return !!(chat.threadId || chat.sync.kind === 'turn' || chat.exchanges.length || (chat.providerId && hasText(chat)))
}

export function status({ sync, outcome, recovery, draftRestored }: Chat) {
  if (sync.kind === 'turn') {
    if (sync.stop === 'requested') return 'stopping'
    return sync.waiting ? 'approval' : 'generating'
  }
  if (sync.kind === 'history') {
    if (sync.error) return 'historyUnavailable'
    if (sync.activity) return sync.activity
  }
  if (!outcome && (recovery || draftRestored)) return 'unconfirmed'
  return outcome
}

export function restoreDraft(chat: Chat, draft: string, error?: Problem): Chat {
  return { ...chat, draft, draftRestored: true, error }
}

export function edit(chat: Chat, patch: Partial<Pick<Chat, 'draft' | 'model'>>): Chat {
  if (chat.sync.kind === 'turn') return chat
  return { ...chat, ...patch, error: undefined,
    draftRestored: patch.draft === undefined ? chat.draftRestored : undefined }
}

export function requestStop(chat: Chat, attempt: number): Chat {
  if (chat.sync.kind !== 'turn' || chat.sync.attempt !== attempt) return chat
  return { ...chat, sync: { ...chat.sync, stop: 'requested' } }
}

type Draft = Chat & { providerId: string; model: string }

function hasDraft(chat: Chat): chat is Draft {
  return chat.sync.kind === 'ready' && hasText(chat) && !!chat.providerId && !!chat.model
}

export function canSend(chat: Chat, providers: Provider[], ready: boolean): chat is Draft {
  return ready && hasDraft(chat) && !!selection(chat, providers).model
}

export function start(chat: Chat, attempt: number): Chat {
  if (!hasDraft(chat)) return chat
  const { recovery } = chat
  const fragments = recovery?.turnId && recovery.items.length
    ? { ...chat.fragments, [recovery.turnId]: recovery.items }
    : chat.fragments
  return { ...chat, fragments, draft: '', draftRestored: undefined, error: undefined, outcome: undefined,
    sync: { kind: 'turn', attempt }, recovery: undefined,
    exchanges: [...chat.exchanges, { text: chat.draft, items: [] }] }
}

export function unfinished(chat: Chat): Recovery | undefined {
  if (chat.sync.kind !== 'turn') return chat.recovery
  const { text, items, turnId } = chat.exchanges.at(-1)!
  return { text, items, turnId, previousId: chat.exchanges.at(-2)?.turnId }
}

// The IPC channel belongs to one attempt. A later connection or retry never
// accepts an event from a terminated attempt, even for the same thread.
export function apply(chat: Chat, attempt: number, event: TurnEvent): Chat {
  const { sync } = chat
  if (sync.kind !== 'turn' || sync.attempt !== attempt) return chat
  const last = chat.exchanges.at(-1)!
  const previous = chat.exchanges.slice(0, -1)
  switch (event.type) {
    case 'started':
      return { ...chat, threadId: event.threadId, title: chat.title || [...last.text.trim()].slice(0, 100).join('') }
    case 'turn':
      return { ...chat, exchanges: [...previous, { ...last, turnId: event.turnId }] }
    case 'waiting':
      return { ...chat, sync: { ...sync, waiting: event.waiting } }
    case 'stopFailed':
      return { ...chat, sync: { ...sync, stop: 'failed' } }
    case 'checkHistory':
      return { ...chat, recovery: unfinished(chat), sync: { kind: 'history' } }
    case 'completed':
    case 'stopped':
    case 'failed': {
      const done: Chat = { ...chat, sync: { kind: 'ready' }, outcome: event.type }
      if (event.type === 'completed') return done
      const error = event.type === 'failed' ? event.reason : undefined
      const uncertain = !!chat.threadId && (error === 'offline' || error === 'timeout' ||
        error === 'transport' || (error === 'requestFailed' && !last.turnId))
      if (uncertain || last.items.length || last.turnId) done.recovery = unfinished(chat)
      if (uncertain) done.sync = { kind: 'history' }
      if (!last.items.length && !last.turnId) {
        return restoreDraft({ ...done, exchanges: previous }, last.text, error)
      }
      const exchange = error ? { ...last, error } : { ...last, stopped: true }
      return { ...done, exchanges: [...previous, exchange] }
    }
  }
  const items = last.items.slice()
  const index = items.findIndex(item => item.id === event.itemId)
  const text = event.type === 'message' ? event.text : (items[index]?.text ?? '') + event.delta
  items[index < 0 ? items.length : index] = { id: event.itemId, text }
  return { ...chat, exchanges: [...previous, { ...last, items }] }
}

export function retryText(chat: Chat) {
  if (chat.sync.kind !== 'ready' || chat.outcome === 'completed') return
  if (chat.draft) return chat.draftRestored ? chat.draft : undefined
  if (chat.recovery) return chat.recovery.text
  const last = chat.exchanges.at(-1)
  return last?.error || last?.stopped ? last.text : undefined
}

// Only unbound, untouched chats can adopt a new default automatically.
export function withProviders(chat: Chat, providers: Provider[]): Chat {
  if (opensNewChat(chat) || hasText(chat)) return chat
  const { provider, model } = selection(chat, providers)
  return model ? chat : blank(chat.id, chat.workspaceId, provider ?? providers[0])
}
