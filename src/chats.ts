import type { Problem, Provider, TurnEvent, Workspace } from './desktop.ts'

export type Exchange = {
  text: string
  items: { id: string; text: string }[]
  error?: Problem
}

export type Chat = {
  id: number
  workspaceId: string
  providerId?: string
  model?: string
  threadId?: string
  draft: string
  exchanges: Exchange[]
  pending?: number
  error?: Problem
}

export function blank(id: number, workspaceId: string, provider?: Provider): Chat {
  return { id, workspaceId, providerId: provider?.id, model: provider?.models[0], draft: '', exchanges: [] }
}

export function folderName(workspace: Workspace) {
  return workspace.path.split(/[\\/]/).at(-1) || workspace.path
}

export function start(chat: Chat, attempt: number): Chat {
  if (chat.pending || !chat.draft.trim() || !chat.providerId || !chat.model) return chat
  return { ...chat, draft: '', pending: attempt, error: undefined,
    exchanges: [...chat.exchanges, { text: chat.draft, items: [] }] }
}

// Each attempt owns the last exchange until its terminal event. The final item
// replaces the streamed preview, even when the server corrected its text.
export function apply(chat: Chat, attempt: number, event: TurnEvent): Chat {
  if (chat.pending !== attempt) return chat
  if (event.type === 'started') return { ...chat, threadId: event.threadId }
  if (event.type === 'completed') return { ...chat, pending: undefined }

  const last = chat.exchanges.at(-1)!
  const previous = chat.exchanges.slice(0, -1)
  if (event.type === 'failed') {
    if (!last.items.length) {
      return { ...chat, pending: undefined, draft: last.text, exchanges: previous, error: event.reason }
    }
    return { ...chat, pending: undefined, exchanges: [...previous, { ...last, error: event.reason }] }
  }
  const items = last.items.slice()
  const index = items.findIndex(item => item.id === event.itemId)
  const text = event.type === 'message' ? event.text : (items[index]?.text ?? '') + event.delta
  items[index < 0 ? items.length : index] = { id: event.itemId, text }
  return { ...chat, exchanges: [...previous, { ...last, items }] }
}

// Only unbound, untouched chats can adopt a new default automatically.
export function withProviders(chat: Chat, providers: Provider[]): Chat {
  if (chat.threadId || chat.pending || chat.draft || chat.exchanges.length) return chat
  const selected = providers.find(p => p.id === chat.providerId)
  if (selected && chat.model && selected.models.includes(chat.model)) return chat
  return blank(chat.id, chat.workspaceId, selected ?? providers[0])
}
