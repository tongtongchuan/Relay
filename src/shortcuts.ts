type Key = Pick<KeyboardEvent, 'key' | 'isComposing' | 'keyCode' | 'shiftKey' | 'ctrlKey' | 'metaKey' | 'altKey' | 'repeat'>

export function composing(e: Key) {
  return e.isComposing || e.keyCode === 229
}

export function shortcut(e: Key, mac: boolean) {
  if (composing(e) || e.repeat || e.altKey) return
  const primary = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey
  if (!primary) return
  const key = e.key.toLowerCase()
  if (e.shiftKey) return key === 's' ? 'sidebar' : undefined
  if (key === 'n') return 'newChat'
  if (key === 'o') return 'folder'
  if (key === ',') return 'settings'
  if (key === 'l') return 'composer'
}

export function sendOnEnter(e: Key) {
  return e.key === 'Enter' && !e.shiftKey && !composing(e)
}
