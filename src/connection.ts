import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import type errors from './connection-errors.json'

type CodexStatus =
  | { state: 'ready'; platform: string; version: string }
  | { state: 'failed'; reason: keyof typeof errors.en }

export type Connection =
  | { state: 'connecting' }
  | CodexStatus
  | { state: 'failed'; reason: 'desktop' | 'transport' }

type Listener = (status: Connection) => void

async function openDesktopConnection(receive: Listener, unsupported: () => void) {
  if (!isTauri()) {
    receive({ state: 'failed', reason: 'desktop' })
    return
  }
  await invoke<void>('connect', { updates: new Channel<CodexStatus | { state: 'unsupported' }>(event => {
    if (event.state === 'unsupported') unsupported()
    else receive(event)
  }) })
}

// The command starts an attempt. Only its channel reports Codex outcomes.
// Disposing a subscription silences late messages and rejections from that attempt.
export function connect(update: Listener, open = openDesktopConnection, unsupported = () => {}) {
  let active = true
  const receive = (status: Connection) => {
    if (!active) return
    if (status.state === 'failed') active = false
    update(status)
  }
  void open(receive, () => { if (active) unsupported() }).catch(() => receive({ state: 'failed', reason: 'transport' }))
  return () => { active = false }
}
