import { useEffect, useLayoutEffect, useState, type Dispatch, type SetStateAction } from 'react'
import { apply, type Chat } from './chats.ts'
import { desktop, problem, type Settings } from './desktop.ts'
import { discover, indexWriter, prepend, reconcile, snapshot } from './history.ts'

type HistoryDesktop = Pick<typeof desktop, 'saveChats' | 'beforeClose' | 'listThreads' | 'history'>

export function useHistory(host: HistoryDesktop, ready: boolean, settings: Settings | undefined,
  chats: Chat[], setChats: Dispatch<SetStateAction<Chat[]>>, chat: Chat | undefined, nextId: () => number) {
  const [saveError, setSaveError] = useState(false)
  const [listError, setListError] = useState(false)
  const [refresh, setRefresh] = useState(0)
  const [writer] = useState(() => indexWriter(host.saveChats, setSaveError))
  const [older, setOlder] = useState<number>()
  const [olderError, setOlderError] = useState<number>()
  const active = chat?.id
  const thread = chat?.threadId
  const available = !!settings && ready

  useLayoutEffect(() => {
    if (settings) writer.schedule(snapshot(chats, active))
  }, [writer, settings, chats, active])

  useEffect(() => {
    const listener = host.beforeClose(writer.flush)
    return () => {
      void listener.then(unlisten => unlisten())
      void writer.flush()
    }
  }, [writer, host])

  useEffect(() => {
    if (!ready) {
      setChats(list => list.map(c => c.pending === undefined ? c :
        apply(c, c.pending, { type: 'failed', reason: 'offline' })))
    }
  }, [ready, setChats])

  useEffect(() => {
    if (!available || !settings) return
    const workspaces = settings.workspaces
    let cancelled = false
    async function load() {
      setListError(false)
      const seen = new Set<string>()
      let cursor: string | undefined
      do {
        const page = await host.listThreads(cursor)
        if (cancelled) return
        const found = discover(page, workspaces, nextId)
        if (found.length) setChats(list => {
          const existing = new Set(list.map(c => c.threadId))
          const extra = found.filter(c => !existing.has(c.threadId))
          return extra.length ? [...list, ...extra] : list
        })
        cursor = page.nextCursor ?? undefined
        if (cursor && seen.has(cursor)) throw new Error('Repeated thread cursor')
        if (cursor) seen.add(cursor)
      } while (cursor)
    }
    void load().catch(() => { if (!cancelled) setListError(true) })
    return () => { cancelled = true }
  }, [available, host, refresh, setChats])

  const needsHistory = chat?.needsHistory
  useEffect(() => {
    if (!available || !thread || !needsHistory) return
    let cancelled = false
    function update(transform: (current: Chat) => Chat) {
      if (!cancelled) setChats(list => list.map(c => c.id === active && c.needsHistory ? transform(c) : c))
    }
    update(c => ({ ...c, historyError: undefined }))
    void host.history(thread).then(page => update(c => reconcile(c, page)),
      reason => update(c => ({ ...c, historyError: problem(reason) })))
    return () => { cancelled = true }
  }, [active, thread, needsHistory, available, host, refresh, setChats])

  useEffect(() => {
    if (!available || !thread || older === undefined || active !== older || !chat?.olderCursor) {
      setOlder(undefined)
      return
    }
    const cursor = chat.olderCursor
    let cancelled = false
    void host.history(thread, cursor).then(page => {
      if (cancelled) return
      if (page.nextCursor === cursor) setOlderError(active)
      else setChats(list => list.map(c => c.id === active ? prepend(c, page) : c))
    }, () => { if (!cancelled) setOlderError(active) }).finally(() => {
      if (!cancelled) setOlder(undefined)
    })
    return () => { cancelled = true }
  }, [available, thread, older, active, chat?.olderCursor, host, setChats])

  return {
    saveError, listError, save: writer.flush,
    reloadHistory: () => setRefresh(n => n + 1),
    loadingOlder: older !== undefined, olderError: active !== undefined && olderError === active,
    loadOlder: () => { setOlderError(undefined); setOlder(active) },
  }
}
