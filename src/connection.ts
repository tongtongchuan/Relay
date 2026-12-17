import { Channel, invoke, isTauri } from '@tauri-apps/api/core'

type Problem = 'missing' | 'storage' | 'launch' | 'timeout' | 'protocol' | 'disconnected'

export type Connection =
  | { state: 'connecting' }
  | { state: 'ready'; platform: string; version: string }
  | { state: 'failed'; reason: Problem | 'desktop' }

export function connect(update: (value: Connection) => void) {
  if (!isTauri()) {
    update({ state: 'failed', reason: 'desktop' })
    return
  }

  // Each attempt has its own channel. A delayed exit from the previous one is harmless.
  let active = true
  const updates = new Channel<Connection>()
  updates.onmessage = message => {
    if (active) update(message)
  }
  void invoke('connect', { updates }).catch(reason => {
    if (active) update({ state: 'failed', reason })
  })
  return () => { active = false }
}
