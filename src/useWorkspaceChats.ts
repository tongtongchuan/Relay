import { useEffect, useRef, useState } from 'react'
import { apply, blank, canSend, start, withProviders, type Chat } from './chats.ts'
import { desktop, problem, type Problem, type Settings } from './desktop.ts'

export type WorkspaceDesktop = Pick<typeof desktop, 'settings' | 'pickWorkspace' | 'selectWorkspace' | 'send'>
type Destination =
  | { kind: 'workspace' | 'new'; workspaceId: string }
  | { kind: 'chat'; chat: Pick<Chat, 'id' | 'workspaceId'> }

export function useWorkspaceChats(ready: boolean, onFocus: () => void, host: WorkspaceDesktop = desktop) {
  const [settings, setSettings] = useState<Settings>()
  const [error, setError] = useState<Problem>()
  const [switching, setSwitching] = useState(false)
  const [chats, setChats] = useState<Chat[]>([])
  const [active, setActive] = useState<number>()
  const sequence = useRef(0)
  const selecting = useRef(false)
  const chat = chats.find(c => c.id === active)
  const workspace = settings?.workspaces.find(w => w.id === chat?.workspaceId)

  function accept(saved: Settings) {
    setSettings(saved)
    setChats(list => list.map(c => withProviders(c, saved.providers)))
  }

  function focus(saved: Settings, destination?: Destination) {
    if (!saved.selected || !saved.workspaces.some(w => w.id === saved.selected)) return
    const existing = destination?.kind === 'chat'
      ? destination.chat
      : destination?.kind !== 'new' && chats.find(c => c.workspaceId === saved.selected)
    if (existing) {
      setActive(existing.id)
    } else {
      const next = blank(++sequence.current, saved.selected, saved.providers[0])
      setChats(list => [next, ...list])
      setActive(next.id)
    }
    onFocus()
  }

  // Selection becomes visible only after the profile has committed it. The
  // native picker returns null on cancellation, leaving the active chat intact.
  async function loadAndFocus(load: () => Promise<Settings | null>, destination?: Destination) {
    // Two navigation events can arrive before React renders the disabled controls.
    if (selecting.current) return
    selecting.current = true
    setSwitching(true)
    setError(undefined)
    try {
      const saved = await load()
      if (saved) {
        if (saved !== settings) accept(saved)
        focus(saved, destination)
      }
    } catch (reason) {
      setError(problem(reason))
    } finally {
      selecting.current = false
      setSwitching(false)
    }
  }

  useEffect(() => { void loadAndFocus(host.settings) }, [])

  function select(destination: Destination) {
    const id = destination.kind === 'chat' ? destination.chat.workspaceId : destination.workspaceId
    return loadAndFocus(
      async () => settings?.selected === id ? settings : host.selectWorkspace(id),
      destination,
    )
  }

  function change(id: number, update: (chat: Chat) => Chat) {
    setChats(list => list.map(c => c.id === id ? update(c) : c))
  }

  function update(patch: Partial<Pick<Chat, 'draft' | 'providerId' | 'model'>>) {
    if (chat) change(chat.id, c => ({ ...c, ...patch, error: undefined }))
  }

  const send = chat && settings && canSend(chat, settings.providers, ready && !switching) ? () => {
    const attempt = ++sequence.current
    const next = start(chat, attempt)
    change(chat.id, () => next)
    void host.send({
      workspaceId: chat.workspaceId, providerId: chat.providerId,
      model: chat.model, threadId: chat.threadId, text: chat.draft,
    }, event => change(chat.id, c => apply(c, attempt, event)))
  } : undefined

  return {
    settings, accept, error, switching, workspace, chats, chat, send, update,
    reload: () => loadAndFocus(host.settings),
    pick: () => loadAndFocus(host.pickWorkspace),
    select,
  }
}
