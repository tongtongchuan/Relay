import { unfinished, type Chat } from './chats.ts'

// Project only durable data. Adding UI state to Chat must never copy a transcript to disk.
function savedChat(chat: Chat) {
  return {
    id: chat.id,
    workspaceId: chat.workspaceId,
    threadId: chat.threadId,
    providerId: chat.providerId,
    model: chat.model,
    draft: chat.draft,
    draftRestored: chat.draftRestored,
    title: chat.title,
    outcome: chat.outcome,
    fragments: chat.fragments,
    recovery: unfinished(chat),
  }
}

type SavedChat = Pick<Chat, keyof ReturnType<typeof savedChat>>
export type ChatIndex = { active?: number | null; chats: SavedChat[] }

export function snapshot(chats: Chat[], active?: number): ChatIndex {
  return { active, chats: chats.map(savedChat) }
}

export function restore(saved: SavedChat): Chat {
  const { recovery } = saved
  const chat: Chat = { ...saved, exchanges: [], needsHistory: !!saved.threadId }
  if (!recovery) return chat
  if (!saved.threadId) {
    return { ...chat, draft: saved.draft || recovery.text, draftRestored: true,
      recovery: undefined, outcome: 'failed', error: 'offline' }
  }
  if (!saved.outcome) chat.outcome = 'failed'
  chat.exchanges = [chat.outcome === 'stopped' ? { ...recovery, stopped: true } : { ...recovery, error: 'offline' }]
  return chat
}

// Coalesce typing and streaming updates. A slow disk can have at most one write
// and one newer snapshot waiting. A failed write stays available for retry.
export function indexWriter(save: (index: ChatIndex) => Promise<void>, onError: (failed: boolean) => void) {
  let pending: ChatIndex | undefined
  let writing: Promise<boolean> | undefined
  let timer: ReturnType<typeof setTimeout> | undefined
  async function drain() {
    try {
      while (pending) {
        const index = pending
        await save(index)
        if (pending === index) pending = undefined
      }
      onError(false)
      return true
    } catch {
      onError(true)
      return false
    } finally {
      writing = undefined
    }
  }
  function flush() {
    clearTimeout(timer)
    timer = undefined
    if (writing) return writing
    if (!pending) return Promise.resolve(true)
    writing = Promise.resolve().then(drain)
    return writing
  }
  return {
    schedule(index: ChatIndex) {
      pending = index
      timer ??= setTimeout(flush, 200)
    },
    flush,
  }
}
