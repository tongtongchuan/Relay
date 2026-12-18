import type { Chat, Exchange } from './chats.ts'
import type { HistoryPage, HistoryTurn } from './desktop.ts'

function exchange(chat: Chat, turn: HistoryTurn): Exchange {
  const { turnId, text, outcome } = turn
  if (outcome === 'completed') return { turnId, text, items: turn.items }
  const items = supplement(turn.items, chat.fragments?.[turnId])
  if (outcome === 'stopped') return { turnId, text, items, stopped: true }
  return { turnId, text, items, error: outcome === 'failed' ? 'requestFailed' : 'offline' }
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
  const recovery = chat.recovery
  if (latest && (recovery || !chat.draftRestored)) next.outcome = page.turns.at(-1)?.outcome ?? 'failed'
  if (!recovery) return next

  const match = recovery.turnId
    ? exchanges.find(t => t.turnId === recovery.turnId)
    : latest && latest.turnId !== recovery.previousId && latest.text === recovery.text ? latest : undefined
  if (match) {
    if (!recovery.turnId && next.draft === recovery.text) next.draft = ''
    next.draftRestored = undefined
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
      next.draftRestored = true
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
