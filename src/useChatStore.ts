import { useEffect, useLayoutEffect, useReducer, useState } from 'react'
import { indexWriter, snapshot } from './chatIndex.ts'
import { initial, reduceChats } from './chatStore.ts'
import { desktop, problem } from './desktop.ts'

export type ChatStorage = Pick<typeof desktop, 'saveChats' | 'beforeClose' | 'listThreads' | 'history'>

export function useChatStore(host: ChatStorage, ready: boolean) {
  const [{ settings, chats, active }, dispatch] = useReducer(reduceChats, initial)
  const chat = chats.find(c => c.id === active)
  const [saveError, setSaveError] = useState(false)
  const [listError, setListError] = useState(false)
  const [refresh, setRefresh] = useState(0)
  const [writer] = useState(() => indexWriter(host.saveChats, setSaveError))
  const [older, setOlder] = useState<number>()
  const [olderError, setOlderError] = useState<number>()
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
    if (!ready) dispatch({ type: 'disconnected' })
  }, [ready])

  useEffect(() => {
    if (!available) return
    let cancelled = false
    async function load() {
      setListError(false)
      const seen = new Set<string>()
      let cursor: string | undefined
      do {
        const page = await host.listThreads(cursor)
        if (cancelled) return
        dispatch({ type: 'discover', page })
        cursor = page.nextCursor ?? undefined
        if (cursor && seen.has(cursor)) throw new Error('Repeated thread cursor')
        if (cursor) seen.add(cursor)
      } while (cursor)
    }
    void load().catch(() => { if (!cancelled) setListError(true) })
    return () => { cancelled = true }
  }, [available, host, refresh])

  const needsHistory = chat?.needsHistory
  useEffect(() => {
    if (!available || !thread || !needsHistory || active === undefined) return
    let cancelled = false
    dispatch({ type: 'historyError', id: active })
    void host.history(thread).then(page => {
      if (!cancelled) dispatch({ type: 'history', id: active, page })
    }, reason => {
      if (!cancelled) dispatch({ type: 'historyError', id: active, error: problem(reason) })
    })
    return () => { cancelled = true }
  }, [active, thread, needsHistory, available, host, refresh])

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
      else dispatch({ type: 'history', id: active, page, cursor })
    }, () => { if (!cancelled) setOlderError(active) }).finally(() => {
      if (!cancelled) setOlder(undefined)
    })
    return () => { cancelled = true }
  }, [available, thread, older, active, chat?.olderCursor, host])

  return {
    settings, chats, chat, dispatch,
    storage: { saveError, listError, save: writer.flush },
    history: {
      reloadHistory: () => setRefresh(n => n + 1),
      loadingOlder: older !== undefined, olderError: active !== undefined && olderError === active,
      loadOlder: () => { setOlderError(undefined); setOlder(active) },
    },
  }
}
