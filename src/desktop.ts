import { Channel, invoke } from '@tauri-apps/api/core'
import errors from './problems.json'

export type Workspace = { id: string; path: string }
export type Provider = { id: string; name: string; baseUrl: string; models: string[] }
export type Settings = { workspaces: Workspace[]; providers: Provider[] }
export type ProviderInput = Omit<Provider, 'id'> & { id?: string; key?: string }
export type Problem = keyof typeof errors.en | 'transport'

export function problem(reason: unknown): Problem {
  return typeof reason === 'string' && Object.hasOwn(errors.en, reason)
    ? reason as Problem : 'transport'
}

export type TurnEvent =
  | { type: 'started'; threadId: string }
  | { type: 'delta'; itemId: string; delta: string }
  | { type: 'message'; itemId: string; text: string }
  | { type: 'completed' }
  | { type: 'failed'; reason: Problem }

type SendInput = {
  workspaceId: string
  providerId: string
  model: string
  threadId?: string
  text: string
}

export const desktop = {
  settings: () => invoke<Settings>('settings'),
  pickWorkspace: () => invoke<Workspace | null>('pick_workspace'),
  saveProvider: (input: ProviderInput) => invoke<Provider>('save_provider', { input }),
  removeProvider: (id: string) => invoke<void>('remove_provider', { id }),
  async send(input: SendInput, report: (event: TurnEvent) => void) {
    try {
      await invoke<void>('send_text', { input, updates: new Channel<TurnEvent>(report) })
    } catch {
      report({ type: 'failed', reason: 'transport' })
    }
  },
}
