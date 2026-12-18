import { useEffect, useEffectEvent } from 'react'

type Key = Pick<KeyboardEvent, 'key' | 'isComposing' | 'keyCode' | 'shiftKey' | 'ctrlKey' | 'metaKey' | 'altKey' | 'repeat'>

export function composing(e: Key) {
  return e.isComposing || e.keyCode === 229
}

export function shortcut(e: Key, mac: boolean) {
  if (composing(e) || e.repeat || e.altKey) return
  if (e.key === 'Escape') return 'escape'
  const primary = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey
  if (!primary) return
  const key = e.key.toLowerCase()
  if (e.shiftKey) return key === 's' ? 'sidebar' : undefined
  if (key === 'n') return 'newChat'
  if (key === 'o') return 'folder'
  if (key === ',') return 'settings'
  if (key === 'l') return 'composer'
}

type Commands = Partial<Record<NonNullable<ReturnType<typeof shortcut>>, () => void>>

export function useShortcuts(mac: boolean, commands: Commands) {
  const handleKey = useEffectEvent((event: KeyboardEvent) => {
    if (event.defaultPrevented || document.querySelector('dialog[open]')) return
    const key = shortcut(event, mac)
    if (!key) return
    if (key === 'escape' && (!commands.escape || event.target instanceof HTMLSelectElement)) return
    // Reserve desktop shortcuts even while the workspace or settings are loading.
    event.preventDefault()
    commands[key]?.()
  })
  useEffect(() => {
    const listener = (event: KeyboardEvent) => handleKey(event)
    window.addEventListener('keydown', listener)
    return () => window.removeEventListener('keydown', listener)
  }, [])
}

export function sendOnEnter(e: Key) {
  return e.key === 'Enter' && !e.shiftKey && !composing(e)
}
