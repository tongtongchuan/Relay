import { useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type Dispatch } from 'react'
import { flushSync } from 'react-dom'
import { acceptsImages, canSend, retryInput, type Chat, type DraftEdit } from './chats.ts'
import { importImages, type ImageSource } from './imageInput.ts'
import { watchHistory } from './history.ts'
import { sidebarReader } from './sidebar.ts'
import { indexWriter, snapshot } from './chatIndex.ts'
import { initial, reduceChats, type Action, type Destination, type OpenTarget, type State } from './chatStore.ts'
import { desktop, problem, type Problem, type Settings } from './desktop.ts'

export type WorkspaceDesktop = Pick<typeof desktop,
  'settings' | 'loadChats' | 'pickWorkspace' | 'selectWorkspace' | 'send' | 'stop'
  | 'storeImage' | 'nativeImages' | 'imageSupport' | 'decide'
  | 'saveChats' | 'beforeClose' | 'listThreads' | 'latestTurn' | 'history'>

// Persistence and read effects share the store's lifetime. Only workspace
// operations are exposed to the window.
function useHistory(host: WorkspaceDesktop, state: State, ready: boolean, dispatch: Dispatch<Action>) {
  const chat = state.chats.find(c => c.id === state.active)
  const available = !!state.settings && ready
  const [saveError, setSaveError] = useState(false)
  const [listError, setListError] = useState(false)
  const [listRefresh, setListRefresh] = useState(0)
  const [refresh, setRefresh] = useState(0)
  const [uploads] = useState(() => new Map<number, Promise<void>>())
  const [writer] = useState(() => indexWriter(host.saveChats, setSaveError))
  const [older, setOlder] = useState<number>()
  const [olderError, setOlderError] = useState<number>()
  const active = chat?.id
  const thread = chat?.threadId

  useLayoutEffect(() => {
    if (state.settings) writer.schedule(snapshot(state.chats, active))
  }, [writer, state, active])

  useEffect(() => {
    const listener = host.beforeClose(async () => {
      if (uploads.size) await Promise.all(uploads.values())
      return writer.flush()
    })
    return () => {
      void listener.then(unlisten => unlisten())
      void writer.flush()
    }
  }, [writer, host, uploads])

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

  const track = useMemo(() => available ? sidebarReader(host.latestTurn, (id, result) =>
    dispatch({ type: 'summary', id, result })) : undefined, [available, host, listRefresh])
  useEffect(() => () => track?.([]), [track])
  useEffect(() => {
    track?.(state.chats, active)
  }, [track, state.chats, active])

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
    chat, uploads,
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
  const { chat, uploads, history, storage } = useHistory(host, state, ready, dispatch)
  const [error, setError] = useState<Problem>()
  const [switching, setSwitching] = useState(false)
  const sequence = useRef(0)
  const selecting = useRef(false)
  const sending = useRef(new Map<number, Promise<void>>())
  const busy = useRef(new Set<number>())
  const [catalog, setCatalog] = useState<Record<string, boolean>>({})
  useEffect(() => {
    if (!ready) return
    let active = true
    void host.imageSupport().then(models => { if (active) setCatalog(models) }).catch(() => {})
    return () => { active = false }
  }, [ready, host])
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

  function attach(source: ImageSource) {
    if (!chat || chat.sync.kind === 'turn' || uploads.has(chat.id) || busy.current.has(chat.id)) return
    const { id } = chat
    dispatch({ type: 'attaching', id })
    const pending = importImages(source, chat.images?.length ?? 0, host).then(result => {
      // Let the index writer observe the updated draft before a pending close can flush.
      flushSync(() => dispatch({ type: 'attached', id, ...result }))
      uploads.delete(id)
    })
    uploads.set(id, pending)
  }

  function submit(draft: Chat) {
    if (!settings || !canSend(draft, settings.providers, ready && !switching, catalog)) return
    if (busy.current.has(draft.id) || uploads.has(draft.id)) return
    busy.current.add(draft.id)
    const attempt = ++sequence.current
    dispatch({ type: 'send', id: draft.id, attempt, text: draft.draft, images: draft.images })
    const queued = host.send({
      attempt, workspaceId: draft.workspaceId, providerId: draft.providerId,
      model: draft.model, threadId: draft.threadId, text: draft.draft, images: draft.images,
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

  function sender(draft?: Chat) {
    return draft && settings && canSend(draft, settings.providers, ready && !switching, catalog)
      ? () => submit(draft) : undefined
  }

  const support = chat && settings ? acceptsImages(chat, settings.providers, catalog) : undefined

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
      send: sender(chat), retry: sender(chat && retryInput(chat)), stop, chooseProvider,
      attach, support, decide: host.decide,
      update: (patch: DraftEdit) => dispatch({ type: 'edit', patch }),
    },
  }
}
