import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type { ChatIndex } from './chatIndex.ts'
import type outcomes from './outcomes.json'
import type messages from './messages.json'
import errors from './problems.json' with { type: 'json' }

export type Workspace = { id: string; path: string }
export type Provider = { id: string; name: string; baseUrl: string; models: string[]; textOnlyModels?: string[] }
export type Settings = { workspaces: Workspace[]; selected: string | null; providers: Provider[] }
export type ProviderInput = Omit<Provider, 'id'> & { id?: string; key?: string }
export type Problem = keyof typeof errors.en | 'transport'

export function problem(reason: unknown): Problem {
  return typeof reason === 'string' && Object.hasOwn(errors.en, reason)
    ? reason as Problem : 'transport'
}

export type Policy = {
  sandbox: { type: string; networkAccess?: boolean | string; writableRoots?: string[] }
  approvalPolicy: string | Record<string, unknown>
  reviewer: string | null
}
export type Prompt = {
  token: string
  kind: keyof typeof messages.en.approvals.headings
  reason?: string | null
  cwd?: string | null
  details: string
  grantRoot?: string | null
  environment?: string | null
  cancelTurn?: boolean
}
export type TurnEvent =
  | { type: 'started'; threadId: string; policy?: Policy }
  | { type: 'approval'; prompt: Prompt }
  | { type: 'resolved'; token: string }
  | { type: 'unsupported' }
  | { type: 'turn'; turnId: string }
  | { type: 'waiting'; waiting: boolean }
  | { type: 'stopped' }
  | { type: 'stopFailed' }
  | { type: 'checkHistory' }
  | { type: 'delta'; itemId: string; delta: string }
  | { type: 'message'; itemId: string; text: string }
  | { type: 'completed' }
  | { type: 'failed'; reason: Problem }

export type Activity = keyof typeof messages.en.chat.activity
export type ThreadSummary = {
  threadId: string
  cwd: string
  model: string
  providerId: string
  preview: string
  activity?: Activity
}
export type ThreadPage = { threads: ThreadSummary[]; nextCursor: string | null }
export type Message = { id: string; text: string }
export type Outcome = keyof typeof outcomes.en
export type TurnSummary = { turnId: string; outcome: Outcome | null; activity?: Activity }
export type HistoryTurn = TurnSummary & { text: string; images?: string[]; items: Message[] }
export type HistoryPage = { turns: HistoryTurn[]; nextCursor: string | null }

type SendInput = {
  attempt: number
  workspaceId: string
  providerId: string
  model: string
  threadId?: string
  text: string
  images?: string[]
}

export const desktop = {
  settings: () => invoke<Settings>('settings'),
  pickWorkspace: () => invoke<Settings | null>('pick_workspace'),
  selectWorkspace: (id: string) => invoke<Settings>('select_workspace', { id }),
  saveProvider: (input: ProviderInput) => invoke<Settings>('save_provider', { input }),
  removeProvider: (id: string) => invoke<Settings>('remove_provider', { id }),
  defaultProvider: (id: string) => invoke<Settings>('default_provider', { id }),
  loadChats: () => invoke<ChatIndex>('load_chats'),
  saveChats: (index: ChatIndex) => invoke<void>('save_chats', { index }),
  listThreads: (cursor?: string) => invoke<ThreadPage>('list_threads', { cursor }),
  latestTurn: (threadId: string) => invoke<TurnSummary | null>('latest_turn', { threadId }),
  history: (threadId: string, cursor?: string) => invoke<HistoryPage>('history', { threadId, cursor }),
  decide: (attempt: number, token: string, allow: boolean) => invoke<void>('decide', { attempt, token, allow }),
  imageSupport: () => invoke<Record<string, boolean>>('image_support'),
  onDrop: (report: (value: string) => void) => listen<string>('relay-image-drop', e => report(e.payload)),
  nativeImages: (source: 'clipboard' | { token: string }) => source === 'clipboard'
    ? invoke<string[]>('paste_image') : invoke<string[]>('dropped_images', source),
  copyText: (text: string) => invoke<void>('copy_text', { text }),
  storeImage: (url: string) => invoke<string>('store_image', { url }),
  previewImage: (id: string) => invoke<string>('preview_image', { id }),
  openLink: (address: string) => invoke<void>('open_link', { address }),
  stop: (attempt: number) => invoke<void>('stop_turn', { attempt }),
  beforeClose: async (flush: () => Promise<boolean>) => {
    if (!isTauri()) return () => {}
    return getCurrentWindow().onCloseRequested(async event => {
      if (!await flush()) event.preventDefault()
    })
  },
  discardAndClose: () => getCurrentWindow().destroy(),
  async send(input: SendInput, report: (event: TurnEvent) => void) {
    try {
      await invoke<void>('send_message', { input, updates: new Channel<TurnEvent>(report) })
    } catch {
      report({ type: 'failed', reason: 'transport' })
    }
  },
}
