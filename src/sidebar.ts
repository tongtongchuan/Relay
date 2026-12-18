import type { Chat } from './chats.ts'
import { problem, type Problem, type TurnSummary } from './desktop.ts'
import { HISTORY_REFRESH_MS } from './history.ts'

export type SummaryResult = { turn: TurnSummary | null } | { error: Problem }

const MAX_RETRY_MS = 60_000

// A summary can label a row but cannot confirm a draft, replace a transcript
// or enable sending. Opening the chat still checks the full history.
export function summarize(chat: Chat, result: SummaryResult): Chat {
  if (chat.sync.kind !== 'history') return chat
  if ('error' in result) {
    return chat.sync.error === result.error ? chat : { ...chat, sync: { kind: 'history', error: result.error } }
  }
  const { turn } = result
  if (turn?.activity) {
    return chat.sync.activity === turn.activity ? chat
      : { ...chat, sync: { kind: 'history', activity: turn.activity } }
  }
  const recovery = chat.recovery
  // A stopped draft may never have reached Codex. Don't borrow the result
  // of its preceding turn, even when the two prompts were identical.
  const unrelated = recovery?.turnId ? turn?.turnId !== recovery.turnId
    : recovery ? turn?.turnId === recovery.previousId : chat.draftRestored
  if (unrelated) {
    return { ...chat, sync: { kind: 'history' } }
  }
  if (turn?.outcome) return { ...chat, outcome: turn.outcome, sync: { kind: 'history' } }
  return { ...chat, sync: { kind: 'history', activity: 'unconfirmed' } }
}

type Job = {
  thread: string
  settled: boolean
  retryMs: number
  timer?: ReturnType<typeof setTimeout>
}

// Serial reads keep the app-server queue available for sends. A waiting or
// failed row goes to the back of the queue after its own delay.
export function sidebarReader(read: (thread: string) => Promise<TurnSummary | null>,
  report: (id: number, result: SummaryResult) => void) {
  const jobs = new Map<number, Job>()
  let queue = Promise.resolve()

  function enqueue(id: number, job: Job, delay = 0) {
    if (delay) {
      job.timer = setTimeout(() => enqueue(id, job), delay)
      return
    }
    queue = queue.then(async () => {
      if (jobs.get(id) !== job) return
      let result: SummaryResult
      try {
        result = { turn: await read(job.thread) }
      } catch (reason) {
        result = { error: problem(reason) }
      }
      if (jobs.get(id) !== job) return
      if ('error' in result) {
        enqueue(id, job, job.retryMs)
        job.retryMs = Math.min(job.retryMs * 2, MAX_RETRY_MS)
      } else if (result.turn?.activity) {
        job.retryMs = HISTORY_REFRESH_MS
        enqueue(id, job, HISTORY_REFRESH_MS)
      } else {
        job.settled = true
      }
      report(id, result)
    })
  }

  return function track(chats: Chat[], active?: number) {
    const keep = new Set<number>()
    for (const chat of chats) {
      const { id, threadId, sync } = chat
      if (id === active || !threadId || sync.kind !== 'history') continue
      if (chat.outcome && !chat.recovery && !sync.activity && !sync.error) continue
      keep.add(id)
      const live = sync.activity === 'generating' || sync.activity === 'approval'
      const previous = jobs.get(id)
      if (previous?.thread === threadId && !(previous.settled && live)) continue
      clearTimeout(previous?.timer)
      const job = { thread: threadId, settled: false, retryMs: HISTORY_REFRESH_MS }
      jobs.set(id, job)
      enqueue(id, job, live ? HISTORY_REFRESH_MS : 0)
    }
    for (const [id, job] of jobs) {
      if (keep.has(id)) continue
      clearTimeout(job.timer)
      jobs.delete(id)
    }
  }
}
