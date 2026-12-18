import { useEffect, useLayoutEffect, useReducer, useRef, useState, type Dispatch } from 'react'
import { canSend, retryText, type Chat } from './chats.ts'
import { watchHistory } from './history.ts'
import { indexWriter, snapshot } from './chatIndex.ts'
import { initial, needsSummary, reduceChats, type Action, type Destination, type OpenTarget, type State } from './chatStore.ts'
import { desktop, problem, type Problem, type Settings } from './desktop.ts'

export type WorkspaceDesktop = Pick<typeof desktop,
  'settings' | 'loadChats' | 'pickWorkspace' | 'selectWorkspace' | 'send' | 'stop'
  | 'saveChats' | 'beforeClose' | 'listThreads' | 'latestOutcome' | 'history'>

// Persistence and read effects share the store's lifetime. Only workspace
// operations are exposed to the window.
function useHistory(host: WorkspaceDesktop, state: State, ready: boolean, dispatch: Dispatch<Action>) {
  const chat = state.chats.find(c => c.id === state.active)
  const available = !!state.settings && ready
  const [saveError, setSaveError] = useState(false)
  const [listError, setListError] = useState(false)
  const [listRefresh, setListRefresh] = useState(0)
  const [refresh, setRefresh] = useState(0)
  const [writer] = useState(() => indexWriter(host.saveChats, setSaveError))
  const [older, setOlder] = useState<number>()
  const [olderError, setOlderError] = useState<number>()
  const active = chat?.id
  const thread = chat?.threadId

  useLayoutEffect(() => {
    if (state.settings) writer.schedule(snapshot(state.chats, active))
  }, [writer, state, active])

  useEffect(() => {
    const listener = host.beforeClose(writer.flush)
    return () => {
      void listener.then(unlisten => unlisten())
      void writer.flush()
    }
  }, [writer, host])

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
  }, [available, host, listRefresh])

  // Resolve missing sidebar labels one at a time. Opening a chat always
  // takes precedence and reads the full page through the effect below.
  const summary = state.chats.find(c => c.id !== active && needsSummary(c))
  useEffect(() => {
    if (!available || !summary?.threadId) return
    let cancelled = false
    void host.latestOutcome(summary.threadId).catch(() => null).then(outcome => {
      if (!cancelled) dispatch({ type: 'summary', id: summary.id, outcome })
    })
    return () => { cancelled = true }
  }, [available, host, summary])

  const needsHistory = chat?.sync.kind === 'history'
  useEffect(() => {
    if (!available || !thread || !needsHistory || active === undefined) return
    return watchHistory(() => host.history(thread), change => dispatch({ type: 'history', id: active, change }))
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
      else dispatch({ type: 'older', id: active, page, cursor })
    }, () => { if (!cancelled) setOlderError(active) }).finally(() => {
      if (!cancelled) setOlder(undefined)
    })
    return () => { cancelled = true }
  }, [available, thread, older, active, chat?.olderCursor, host])

  return {
    chat,
    storage: { saveError, listError, save: writer.flush, reloadList: () => setListRefresh(n => n + 1) },
    history: {
      reloadHistory: () => setRefresh(n => n + 1),
      loadingOlder: older !== undefined, olderError: active !== undefined && olderError === active,
      loadOlder: () => { setOlderError(undefined); setOlder(active) },
    },
  }
}

export function useWorkspaceChats(ready: boolean, onFocus: () => void, host: WorkspaceDesktop = desktop) {
  const [state, dispatch] = useReducer(reduceChats, initial)
  const { settings, chats } = state
  const { chat, history, storage } = useHistory(host, state, ready, dispatch)
  const [error, setError] = useState<Problem>()
  const [switching, setSwitching] = useState(false)
  const sequence = useRef(0)
  const selecting = useRef(false)
  const sending = useRef(new Map<number, Promise<void>>())
  const busy = useRef(new Set<number>())
  const workspace = settings?.workspaces.find(w => w.id === chat?.workspaceId)

  // Do not move focus until the desktop confirms the requested workspace.
  // Guard overlapping clicks synchronously, before React disables the controls.
  async function navigate(destination: Destination | { kind: 'restore' } | { kind: 'pick' }) {
    if (selecting.current) return
    selecting.current = true
    setSwitching(true)
    setError(undefined)
    try {
      let next: { settings: Settings; target: OpenTarget }
      if (destination.kind === 'restore') {
        const [profile, index] = await Promise.all([host.settings(), host.loadChats()])
        next = { settings: profile, target: { kind: 'restore', index } }
      } else if (destination.kind === 'pick') {
        const picked = await host.pickWorkspace()
        if (!picked) return
        next = { settings: picked, target: destination }
      } else {
        const id = destination.kind === 'chat' ? destination.chat.workspaceId : destination.workspaceId
        const saved = settings?.selected === id ? settings : await host.selectWorkspace(id)
        if (saved.selected !== id) return setError('missingWorkspace')
        next = { settings: saved, target: destination }
      }
      const { selected, workspaces } = next.settings
      if (selected && !workspaces.some(w => w.id === selected)) return setError('missingWorkspace')
      dispatch({ type: 'open', ...next })
      if (selected) onFocus()
    } catch (reason) {
      setError(problem(reason))
    } finally {
      selecting.current = false
      setSwitching(false)
    }
  }

  useEffect(() => { void navigate({ kind: 'restore' }) }, [])
  useEffect(() => {
    if (!ready) dispatch({ type: 'disconnected' })
  }, [ready])

  function chooseProvider(providerId: string) {
    const provider = settings?.providers.find(p => p.id === providerId)
    if (provider && !selecting.current) dispatch({ type: 'provider', provider })
  }

  function submit(draft: Chat) {
    if (!settings || !canSend(draft, settings.providers, ready && !switching)) return
    if (busy.current.has(draft.id)) return
    busy.current.add(draft.id)
    const attempt = ++sequence.current
    dispatch({ type: 'send', id: draft.id, attempt, text: draft.draft })
    const queued = host.send({
      attempt, workspaceId: draft.workspaceId, providerId: draft.providerId,
      model: draft.model, threadId: draft.threadId, text: draft.draft,
    }, event => dispatch({ type: 'event', id: draft.id, attempt, event }))
    sending.current.set(attempt, queued)
    void queued.finally(() => {
      sending.current.delete(attempt)
      busy.current.delete(draft.id)
    })
  }

  async function stop() {
    if (chat?.sync.kind !== 'turn' || chat.sync.stop === 'requested') return
    const { attempt } = chat.sync
    dispatch({ type: 'stop', id: chat.id, attempt })
    try {
      // Even an immediate stop must reach the same queue after the submission.
      await sending.current.get(attempt)
      await host.stop(attempt)
    } catch {
      dispatch({ type: 'event', id: chat.id, attempt, event: { type: 'stopFailed' } })
    }
  }

  const retryDraft = chat && retryText(chat)
  const send = chat && settings && canSend(chat, settings.providers, ready && !switching)
    ? () => submit(chat) : undefined
  const retry = chat && retryDraft && settings && canSend({ ...chat, draft: retryDraft }, settings.providers, ready && !switching)
    ? () => submit({ ...chat, draft: retryDraft }) : undefined

  return {
    settings, workspace, chats, chat, history, storage,
    accept: (settings: Settings) => dispatch({ type: 'settings', settings }),
    navigation: {
      error, switching,
      reload: () => navigate({ kind: 'restore' }),
      pick: () => navigate({ kind: 'pick' }),
      select: (destination: Destination) => navigate(destination),
    },
    composer: {
      send, stop, retry, chooseProvider,
      update: (patch: Partial<Pick<Chat, 'draft' | 'model'>>) => dispatch({ type: 'edit', patch }),
    },
  }
}
