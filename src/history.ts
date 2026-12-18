import { restoreDraft, type Chat, type Exchange } from './chats.ts'
import { problem, type HistoryPage, type HistoryTurn } from './desktop.ts'

export const HISTORY_REFRESH_MS = 5000

// Subscribe only while this thread is selected. A read can outlive selection,
// so discard late pages and cancel any scheduled check on unsubscribe.
export function watchHistory(read: () => Promise<HistoryPage>, update: (change: (chat: Chat) => Chat) => void) {
  let cancelled = false
  let timer: ReturnType<typeof setTimeout> | undefined

  async function load() {
    try {
      const page = await read()
      if (cancelled) return
      update(chat => reconcile(chat, page))
      if (page.turns.at(-1)?.activity) timer = setTimeout(load, HISTORY_REFRESH_MS)
    } catch (reason) {
      if (!cancelled) update(chat => ({ ...chat, sync: { kind: 'history', error: problem(reason) } }))
    }
  }

  update(chat => chat.sync.kind === 'history' && chat.sync.error ? { ...chat, sync: { kind: 'history' } } : chat)
  void load()
  return () => {
    cancelled = true
    clearTimeout(timer)
  }
}

function exchange(chat: Chat, turn: HistoryTurn): Exchange {
  const { turnId, text, outcome } = turn
  const input = { turnId, text, ...(turn.images?.length && { images: turn.images }) }
  if (outcome === 'completed') return { ...input, items: turn.items }
  const items = supplement(turn.items, chat.fragments?.[turnId])
  if (outcome === 'stopped') return { ...input, items, stopped: true }
  if (outcome === 'failed') return { ...input, items, error: 'requestFailed' }
  return { ...input, items }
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
  const latest = page.turns.at(-1)
  const next: Chat = { ...chat, exchanges, olderCursor: page.nextCursor ?? undefined,
    sync: { kind: 'ready' } }
  const recovery = chat.recovery
  if (latest?.outcome === null) {
    next.sync = { kind: 'history', activity: latest.activity ?? 'unconfirmed' }
    next.outcome = undefined
  } else if (latest && (recovery || !chat.draftRestored)) {
    next.outcome = latest.outcome
  }
  if (!recovery) return next

  const index = recovery.turnId
    ? page.turns.findIndex(t => t.turnId === recovery.turnId)
    : latest && latest.turnId !== recovery.previousId && latest.text === recovery.text &&
        (latest.images ?? []).join() === (recovery.images ?? []).join() ? exchanges.length - 1 : -1
  const match = page.turns[index]
  if (match) {
    const restored = next.draftRestored && next.draft === recovery.text
    // A disconnect can restore an image draft even after turn/start succeeded.
    // Keep it editable until Codex confirms whether the turn finished.
    const finished = match.outcome === 'completed' || match.outcome === 'stopped'
    if (restored && finished) {
      next.draft = ''
      next.images = undefined
    }
    next.draftRestored = restored && !finished ? true : undefined
    next.error = undefined
    if (match.outcome === 'completed') {
      next.recovery = undefined
    } else {
      exchanges[index].items = supplement(exchanges[index].items, recovery.items)
      next.recovery = { ...recovery, turnId: match.turnId }
    }
  } else {
    if (next.sync.kind === 'ready') next.outcome = chat.outcome
    const last = chat.exchanges.at(-1)
    const error = chat.error ?? (last?.turnId === recovery.turnId ? last?.error : undefined)
    if (recovery.items.length || (next.draft || next.images?.length) && !next.draftRestored) {
      exchanges.push(next.outcome === 'stopped' ? { ...recovery, stopped: true } : { ...recovery, error })
    } else {
      return restoreDraft({ ...next, recovery: undefined }, recovery.text, error, recovery.images)
    }
  }
  return next
}

export function prepend(chat: Chat, page: HistoryPage): Chat {
  const known = new Set(chat.exchanges.map(t => t.turnId))
  const older = page.turns.filter(t => !known.has(t.turnId)).map(turn => exchange(chat, turn))
  return { ...chat, exchanges: [...older, ...chat.exchanges], olderCursor: page.nextCursor ?? undefined }
}
