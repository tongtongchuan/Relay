import { useEffect, useRef, useState } from 'react'
import { canSend, retryText, type Chat } from './chats.ts'
import type { Destination } from './chatStore.ts'
import { desktop, problem, type Problem, type Settings } from './desktop.ts'
import { useChatStore, type ChatStorage } from './useChatStore.ts'

export type WorkspaceDesktop = ChatStorage & Pick<typeof desktop,
  'settings' | 'loadChats' | 'pickWorkspace' | 'selectWorkspace' | 'send' | 'stop'>

export function useWorkspaceChats(ready: boolean, onFocus: () => void, host: WorkspaceDesktop = desktop) {
  const { settings, chats, chat, dispatch, history, storage } = useChatStore(host, ready)
  const [error, setError] = useState<Problem>()
  const [switching, setSwitching] = useState(false)
  const sequence = useRef(0)
  const selecting = useRef(false)
  const sending = useRef(new Map<number, Promise<void>>())
  const busy = useRef(new Set<number>())
  const workspace = settings?.workspaces.find(w => w.id === chat?.workspaceId)

  // All navigation shares a synchronous guard, including clicks before the next render.
  async function select(destination: Destination | { kind: 'restore' } | { kind: 'pick' }) {
    if (selecting.current) return
    selecting.current = true
    setSwitching(true)
    setError(undefined)
    try {
      if (destination.kind === 'restore') {
        const [saved, index] = await Promise.all([host.settings(), host.loadChats()])
        dispatch({ type: 'restore', settings: saved, index })
        if (saved.selected) onFocus()
      } else if (destination.kind === 'pick') {
        const saved = await host.pickWorkspace()
        if (!saved) return
        dispatch({ type: 'focus', settings: saved })
        onFocus()
      } else {
        const id = destination.kind === 'chat' ? destination.chat.workspaceId : destination.workspaceId
        const saved = settings?.selected === id ? settings : await host.selectWorkspace(id)
        dispatch({ type: 'focus', settings: saved, destination })
        onFocus()
      }
    } catch (reason) {
      setError(problem(reason))
    } finally {
      selecting.current = false
      setSwitching(false)
    }
  }

  useEffect(() => { void select({ kind: 'restore' }) }, [])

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
    if (!chat?.pending || chat.stopping) return
    const attempt = chat.pending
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
    settings, error, switching, workspace, chats, chat, send, stop, retry, chooseProvider, history, storage,
    accept: (settings: Settings) => dispatch({ type: 'settings', settings }),
    update: (patch: Partial<Pick<Chat, 'draft' | 'model'>>) => dispatch({ type: 'edit', patch }),
    reload: () => select({ kind: 'restore' }),
    pick: () => select({ kind: 'pick' }),
    select,
  }
}
