import type { ThreadSummary } from './desktop.ts'
import { blank, restoreDraft, unfinished, type Chat } from './chats.ts'

// Project only durable data. Adding UI state to Chat must never copy a transcript to disk.
function savedChat(chat: Chat) {
  return {
    id: chat.id,
    workspaceId: chat.workspaceId,
    threadId: chat.threadId,
    providerId: chat.providerId,
    model: chat.model,
    draft: chat.draft,
    images: chat.images,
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

export function fromThread(id: number, workspaceId: string, thread: ThreadSummary): Chat {
  return { ...blank(id, workspaceId), threadId: thread.threadId, providerId: thread.providerId,
    model: thread.model, title: thread.preview, sync: { kind: 'history', activity: thread.activity } }
}

export function restore(saved: SavedChat): Chat {
  const { recovery } = saved
  const chat: Chat = { ...saved, exchanges: [], sync: saved.threadId ? { kind: 'history' } : { kind: 'ready' } }
  if (!recovery) return chat
  if (!saved.threadId) {
    return restoreDraft({ ...chat, recovery: undefined, outcome: 'failed' }, saved.draft || recovery.text, 'offline', saved.images ?? recovery.images)
  }
  chat.exchanges = [chat.outcome === 'stopped' ? { ...recovery, stopped: true } : recovery]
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
