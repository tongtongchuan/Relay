import { unfinished, type Chat, type Exchange, type SavedChat } from './chats.ts'
import type { HistoryPage, HistoryTurn, ThreadPage, Workspace } from './desktop.ts'

export type ChatIndex = { active?: number | null; chats: SavedChat[] }

export function snapshot(chats: Chat[], active?: number): ChatIndex {
  return { active, chats: chats.map(chat => {
    const { id, workspaceId, threadId, providerId, model, draft, title, outcome, fragments } = chat
    return { id, workspaceId, threadId, providerId, model, draft, title, outcome, fragments, recovery: unfinished(chat) }
  }) }
}

export function restore(saved: SavedChat): Chat {
  const { recovery } = saved
  const chat: Chat = { ...saved, exchanges: [], needsHistory: !!saved.threadId }
  if (!recovery) return chat
  if (!saved.threadId) {
    return { ...chat, draft: saved.draft || recovery.text, recovery: undefined, outcome: 'failed', error: 'offline' }
  }
  if (!saved.outcome) chat.outcome = 'failed'
  chat.exchanges = [chat.outcome === 'stopped' ? { ...recovery, stopped: true } : { ...recovery, error: 'offline' }]
  return chat
}

// Recover threads created before the local index existed or just before a crash.
// A catalog change must never retarget a saved chat.
export function discover(page: ThreadPage, workspaces: Workspace[], nextId: () => number): Chat[] {
  return page.threads.flatMap(thread => {
    const workspace = workspaces.find(w => w.path === thread.cwd)
    if (!workspace || !thread.preview) return []
    return [restore({ id: nextId(), workspaceId: workspace.id, threadId: thread.threadId,
      providerId: thread.providerId, model: thread.model, title: thread.preview, draft: '' })]
  })
}

function exchange(chat: Chat, turn: HistoryTurn): Exchange {
  const { turnId, text, status } = turn
  if (status === 'completed') return { turnId, text, items: turn.items }
  const items = supplement(turn.items, chat.fragments?.[turnId])
  if (status === 'interrupted') return { turnId, text, items, stopped: true }
  return { turnId, text, items, error: status === 'failed' ? 'requestFailed' : 'offline' }
}

// Codex can omit streamed items that never received item/completed.
function supplement(items: Exchange['items'], fragments?: Exchange['items']) {
  if (!fragments?.length) return items
  return [...items, ...fragments.filter(part => !items.some(item => item.id === part.id))]
}

// Retries are always explicit. Match a known turn ID first. When the reply to
// turn/start was lost, only consider a new turn after the previous known one.
export function reconcile(chat: Chat, page: HistoryPage): Chat {
  const exchanges = page.turns.map(turn => exchange(chat, turn))
  const latest = exchanges.at(-1)
  const next: Chat = { ...chat, exchanges, olderCursor: page.nextCursor ?? undefined,
    needsHistory: false, historyError: undefined }
  if (latest) next.outcome = latest.stopped ? 'stopped' : latest.error ? 'failed' : 'completed'
  const recovery = chat.recovery
  if (!recovery) return next

  const match = recovery.turnId
    ? exchanges.find(t => t.turnId === recovery.turnId)
    : latest && latest.turnId !== recovery.previousId && latest.text === recovery.text ? latest : undefined
  if (match) {
    if (!recovery.turnId && next.draft === recovery.text) next.draft = ''
    next.error = undefined
    if (!match.error && !match.stopped) {
      next.recovery = undefined
    } else {
      match.items = supplement(match.items, recovery.items)
      next.recovery = { ...recovery, turnId: match.turnId }
    }
  } else {
    next.outcome = chat.outcome ?? 'failed'
    if (recovery.items.length || next.draft && next.draft !== recovery.text) {
      exchanges.push(next.outcome === 'stopped' ? { ...recovery, stopped: true } : { ...recovery, error: 'offline' })
    } else {
      next.draft = recovery.text
      next.error = 'offline'
      next.recovery = undefined
    }
  }
  return next
}

export function prepend(chat: Chat, page: HistoryPage): Chat {
  const known = new Set(chat.exchanges.map(t => t.turnId))
  const older = page.turns.filter(t => !known.has(t.turnId)).map(turn => exchange(chat, turn))
  return { ...chat, exchanges: [...older, ...chat.exchanges], olderCursor: page.nextCursor ?? undefined }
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
