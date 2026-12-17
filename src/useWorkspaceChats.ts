import { useEffect, useRef, useState } from 'react'
import { apply, blank, canSend, start, withProviders, type Chat } from './chats'
import { desktop, problem, type Problem, type Settings } from './desktop'

export function useWorkspaceChats(ready: boolean, onFocus: () => void) {
  const [settings, setSettings] = useState<Settings>()
  const [error, setError] = useState<Problem>()
  const [switching, setSwitching] = useState(false)
  const [chats, setChats] = useState<Chat[]>([])
  const [active, setActive] = useState<number>()
  const sequence = useRef(0)
  const chat = chats.find(c => c.id === active)
  const workspace = settings?.workspaces.find(w => w.id === chat?.workspaceId)

  function accept(saved: Settings) {
    setSettings(saved)
    setChats(list => list.map(c => withProviders(c, saved.providers)))
  }

  function focus(saved: Settings, destination?: Chat | 'new') {
    if (!saved.selected || !saved.workspaces.some(w => w.id === saved.selected)) return
    const existing = destination ?? chats.find(c => c.workspaceId === saved.selected)
    if (existing && existing !== 'new') {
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
  async function open(load: () => Promise<Settings | null>, destination?: Chat | 'new') {
    if (switching) return
    setSwitching(true)
    setError(undefined)
    try {
      const saved = await load()
      if (saved) {
        accept(saved)
        focus(saved, destination)
      }
    } catch (reason) {
      setError(problem(reason))
    } finally {
      setSwitching(false)
    }
  }

  useEffect(() => { void open(desktop.settings) }, [])

  function select(id: string, destination?: Chat | 'new') {
    if (switching) return
    if (settings?.selected === id) {
      setError(undefined)
      focus(settings, destination)
    } else {
      void open(() => desktop.selectWorkspace(id), destination)
    }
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
    void desktop.send({
      workspaceId: chat.workspaceId, providerId: chat.providerId,
      model: chat.model, threadId: chat.threadId, text: chat.draft,
    }, event => change(chat.id, c => apply(c, attempt, event)))
  } : undefined

  return {
    settings, accept, error, switching, workspace, chats, chat, send, update,
    reload: () => open(desktop.settings),
    pick: () => open(desktop.pickWorkspace),
    openFolder: (id: string) => select(id),
    newChat: (id: string) => select(id, 'new'),
    focusChat: (target: Chat) => select(target.workspaceId, target),
  }
}
