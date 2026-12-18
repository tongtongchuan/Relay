import { useEffect, useRef, useState } from 'react'
import { apply, blank, canSend, opensNewChat, retryText, start, withProviders, type Chat } from './chats.ts'
import { desktop, problem, type Problem, type Provider, type Settings } from './desktop.ts'
import { restore } from './history.ts'
import { useHistory } from './useHistory.ts'

export type WorkspaceDesktop = Pick<typeof desktop,
  'settings' | 'pickWorkspace' | 'selectWorkspace' | 'send' | 'stop' | 'loadChats'
  | 'saveChats' | 'listThreads' | 'history' | 'beforeClose'>

type Destination =
  | { kind: 'workspace'; workspaceId: string }
  | { kind: 'new'; workspaceId: string; provider?: Provider }
  | { kind: 'chat'; chat: Pick<Chat, 'id' | 'workspaceId'> }

export function useWorkspaceChats(ready: boolean, onFocus: () => void, host: WorkspaceDesktop = desktop) {
  const [settings, setSettings] = useState<Settings>()
  const [error, setError] = useState<Problem>()
  const [switching, setSwitching] = useState(false)
  const [chats, setChats] = useState<Chat[]>([])
  const [active, setActive] = useState<number>()
  const sequence = useRef(0)
  const nextId = () => ++sequence.current
  const selecting = useRef(false)
  const sending = useRef(new Map<number, Promise<void>>())
  const busy = useRef(new Set<number>())
  const chat = chats.find(c => c.id === active)
  const workspace = settings?.workspaces.find(w => w.id === chat?.workspaceId)
  const history = useHistory(host, ready, settings, chats, setChats, chat, nextId)

  function accept(saved: Settings) {
    setSettings(saved)
    setChats(list => list.map(c => withProviders(c, saved.providers)))
  }

  function focus(saved: Settings, list: Chat[], destination?: Destination) {
    if (!saved.selected || !saved.workspaces.some(w => w.id === saved.selected)) return
    const existing = destination?.kind === 'chat'
      ? destination.chat
      : destination?.kind !== 'new' && list.find(c => c.workspaceId === saved.selected)
    if (existing) {
      setActive(existing.id)
    } else {
      const provider = destination?.kind === 'new' ? destination.provider : undefined
      const next = blank(nextId(), saved.selected, provider ?? saved.providers[0])
      setChats(previous => [next, ...previous])
      setActive(next.id)
    }
    onFocus()
  }

  // All navigation shares a synchronous guard, including clicks before the next render.
  async function select(destination: Destination | { kind: 'restore' } | { kind: 'pick' }) {
    if (selecting.current) return
    selecting.current = true
    setSwitching(true)
    setError(undefined)
    try {
      if (destination.kind === 'restore') {
        const [saved, index] = await Promise.all([host.settings(), host.loadChats()])
        const list = index.chats.map(c => withProviders(restore(c), saved.providers))
        for (const c of list) sequence.current = Math.max(sequence.current, c.id)
        const last = list.find(c => c.id === index.active && c.workspaceId === saved.selected)
        setChats(list)
        setSettings(saved)
        focus(saved, list, last && { kind: 'chat', chat: last })
      } else if (destination.kind === 'pick') {
        const saved = await host.pickWorkspace()
        if (saved) {
          accept(saved)
          focus(saved, chats)
        }
      } else {
        const id = destination.kind === 'chat' ? destination.chat.workspaceId : destination.workspaceId
        const saved = settings?.selected === id ? settings : await host.selectWorkspace(id)
        if (saved !== settings) accept(saved)
        focus(saved, chats, destination)
      }
    } catch (reason) {
      setError(problem(reason))
    } finally {
      selecting.current = false
      setSwitching(false)
    }
  }

  useEffect(() => { void select({ kind: 'restore' }) }, [])

  function change(id: number, update: (chat: Chat) => Chat) {
    setChats(list => list.map(c => c.id === id ? update(c) : c))
  }

  function update(patch: Partial<Pick<Chat, 'draft' | 'model'>>) {
    if (!chat || chat.pending !== undefined) return
    change(chat.id, c => ({ ...c, ...patch, error: undefined }))
  }

  function chooseProvider(providerId: string) {
    const provider = settings?.providers.find(p => p.id === providerId)
    if (!provider || !chat || provider.id === chat.providerId) return
    if (opensNewChat(chat)) {
      void select({ kind: 'new', workspaceId: chat.workspaceId, provider })
    } else {
      change(chat.id, c => ({ ...c, providerId, model: provider.models[0], error: undefined }))
    }
  }

  function submit(draft: Chat) {
    if (!settings || !canSend(draft, settings.providers, ready && !switching)) return
    if (busy.current.has(draft.id)) return
    busy.current.add(draft.id)
    const attempt = nextId()
    change(draft.id, () => start(draft, attempt))
    const queued = host.send({
      attempt, workspaceId: draft.workspaceId, providerId: draft.providerId,
      model: draft.model, threadId: draft.threadId, text: draft.draft,
    }, event => change(draft.id, c => apply(c, attempt, event)))
    sending.current.set(attempt, queued)
    void queued.finally(() => {
      sending.current.delete(attempt)
      busy.current.delete(draft.id)
    })
  }

  async function stop() {
    if (!chat?.pending || chat.stopping) return
    const attempt = chat.pending
    change(chat.id, c => c.pending === attempt ? { ...c, stopping: true, stopFailed: false } : c)
    try {
      // Even an immediate stop must reach the same queue after the submission.
      await sending.current.get(attempt)
      await host.stop(attempt)
    } catch {
      change(chat.id, c => apply(c, attempt, { type: 'stopFailed' }))
    }
  }

  const retryDraft = chat && retryText(chat)
  const send = chat && settings && canSend(chat, settings.providers, ready && !switching)
    ? () => submit(chat) : undefined
  const retry = chat && retryDraft && settings && canSend({ ...chat, draft: retryDraft }, settings.providers, ready && !switching)
    ? () => submit({ ...chat, draft: retryDraft }) : undefined

  return {
    settings, accept, error, switching, workspace, chats, chat, send, stop, retry, update, chooseProvider, history,
    reload: () => select({ kind: 'restore' }),
    pick: () => select({ kind: 'pick' }),
    select,
  }
}
