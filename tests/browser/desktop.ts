import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import type { Channel } from '@tauri-apps/api/core'
import type { ProviderInput, Settings, TurnEvent, desktop } from '../../src/desktop'

type Submission = Parameters<typeof desktop.send>[0]
type Decision = { attempt: number; token: string; allow: boolean }

let settings: Settings = { providers: [], workspaces: [], selected: null }
const submissions: Submission[] = []
const decisions: Decision[] = []
const turns = new Map<number, Channel<TurnEvent>>()
const images = new Map<string, string>()

function report(attempt: number, event: TurnEvent) {
  const turn = turns.get(attempt)
  if (!turn) throw Error('Unexpected turn ' + attempt)
  turn.onmessage(event)
}

declare global {
  interface Window {
    relayTest: { submissions: Submission[]; decisions: Decision[]; report: typeof report }
  }
}

window.relayTest = { submissions, decisions, report }
Object.assign(window, { isTauri: true })
mockWindows('main')
mockIPC((command, args) => {
  switch (command) {
    case 'connect': {
      const { updates } = args as { updates: Channel<unknown> }
      updates.onmessage({ state: 'ready', platform: 'Linux', version: 'test' })
      return
    }
    case 'settings': return settings
    case 'load_chats': return { chats: [] }
    case 'save_chats': return
    case 'list_threads': return { threads: [], nextCursor: null }
    case 'image_support': return { vision: true }
    case 'pick_workspace': {
      const workspace = { id: 'local', path: '/test/项目 A' }
      settings = { ...settings, selected: workspace.id, workspaces: [workspace] }
      return settings
    }
    case 'save_provider': {
      const { input } = args as { input: ProviderInput }
      const { name, baseUrl, models, textOnlyModels } = input
      if (!input.key) throw 'missingKey'
      const provider = { id: name, name, baseUrl, models, textOnlyModels }
      settings = { ...settings, providers: [...settings.providers, provider] }
      return settings
    }
    case 'store_image': {
      const id = crypto.randomUUID()
      images.set(id, (args as { url: string }).url)
      return id
    }
    case 'preview_image': return images.get((args as { id: string }).id)
    case 'send_message': {
      const { input, updates } = args as { input: Submission; updates: Channel<TurnEvent> }
      submissions.push(input)
      turns.set(input.attempt, updates)
      report(input.attempt, { type: 'started', threadId: 'thread-' + input.attempt })
      report(input.attempt, { type: 'turn', turnId: 'turn-' + input.attempt })
      return
    }
    case 'decide': {
      const decision = args as Decision
      decisions.push(decision)
      report(decision.attempt, { type: 'resolved', token: decision.token })
      return
    }
    case 'stop_turn':
      report((args as { attempt: number }).attempt, { type: 'stopped' })
      return
    default: throw Error('Unexpected desktop command ' + command)
  }
}, { shouldMockEvents: true })
