import { useEffect, useEffectEvent, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { folderName, opensNewChat, status, type Chat } from './chats'
import { ChatView } from './ChatView'
import { connect, type Connection } from './connection'
import { desktop } from './desktop'
import { useWorkspaceChats } from './useWorkspaceChats'
import { Icon } from './Icon'
import { Language, useTranslations } from './i18n'
import { mac, PreferencesDialog, usePreferences } from './Preferences'
import { PermissionStatus } from './Approvals'
import { composing, shortcut } from './shortcuts'
import { Providers } from './Providers'
import logo from './relay.svg'
import './style.css'
import './markdown.css'

const narrow = window.matchMedia('(max-width: 720px)')

function Welcome({ workspace, choose, disabled }: { workspace: boolean; choose: () => void; disabled: boolean }) {
  const { messages: { welcome, providerSettings, navigation } } = useTranslations()
  return (
    <section className="welcome">
      <svg width="184" viewBox="0 0 184 126" fill="none" aria-hidden="true">
        <g stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
          <g transform="rotate(-8 85 69)">
            <path fill="var(--accent)" d="M39 92V43q0-7 7-7h22l10 10h41q7 0 7 7v40q0 7-7 7H46q-7 0-7-8Z" />
            <path fill="var(--paper)" d="M48 89V57q0-5 5-5h58q5 0 5 5v32Z" />
            <path fill="var(--accent)" d="M40 94l10-29q1-4 6-4h72q8 0 5 8l-10 26q-2 5-8 5H47q-8 0-7-6Z" />
          </g>
          <g transform="rotate(9 123 42)">
            <path fill="currentColor" d="M104 20h37q10 0 10 10v22q0 10-10 10h-18l-14 11V62h-5q-10 0-10-10V30q0-10 10-10Z" />
            <path stroke="var(--paper)" strokeWidth="5" d="M111 41h.1m11 0h.1m11 0h.1" />
          </g>
          <path d="M21 64h9m-4.5-4.5v9M72 13v12m-6-6h12m69 65h9m-4.5-4.5v9" />
        </g>
      </svg>
      <h1>{workspace ? welcome.connectProviderTitle : welcome.chooseWorkspaceTitle}</h1>
      <p>{workspace ? welcome.providerSetupHint : welcome.workspaceAccessHint}</p>
      <button className="primary" disabled={disabled} onClick={choose}>
        <Icon name={workspace ? 'plus' : 'folder'} />{workspace ? providerSettings.addProvider : navigation.chooseFolder}
      </button>
    </section>
  )
}

function Notice({ message, label, action }: { message: string; label: string; action: () => void }) {
  return <div className="notice" role="alert">{message}<button onClick={action}>{label}</button></div>
}

function ChatRow({ chat, provider, selected, select }: {
  chat: Chat; provider?: string; selected: boolean; select: () => void
}) {
  const { messages, chatStatus } = useTranslations()
  const state = status(chat)
  const label = state && chatStatus[state]
  return (
    <button className="row chat" aria-current={selected} onClick={select}>
      <span className="clip">
        <span className="clip">{chat.title || chat.exchanges[0]?.text.trim() ||
          (chat.exchanges[0]?.images?.length || chat.images?.length ? messages.images.imageLabel : messages.chat.newChat)}</span>
        {(provider || label) && <small>
          {provider && <span className="clip">{provider}</span>}
          {label && <span className="chat-state" data-status={state}>{label}</span>}
        </small>}
      </span>
    </button>
  )
}

function App() {
  const options = usePreferences()
  return <Language value={options.locale}><Workspace options={options} /></Language>
}

function focusComposer() {
  document.querySelector<HTMLTextAreaElement>('.composer textarea')?.focus({ preventScroll: true })
}

function Workspace({ options }: { options: ReturnType<typeof usePreferences> }) {
  const { messages, connectionErrors, failures } = useTranslations()
  const { actions, navigation, providerSettings, preferences } = messages
  const [unsupported, setUnsupported] = useState(false)
  const [modal, setModal] = useState<'providers' | 'settings'>()
  const [compact, setCompact] = useState(narrow.matches)
  const previousFocus = useRef<HTMLElement | null>(null)
  const [sidebar, setSidebar] = useState(!narrow.matches)
  const [attempt, setAttempt] = useState(0)
  const [connection, setConnection] = useState<Connection>({ state: 'connecting' })
  const {
    settings, accept, workspace, chats, chat, composer, history, storage,
    navigation: { error, switching, reload, pick, select },
  } = useWorkspaceChats(connection.state === 'ready', () => {
    if (narrow.matches) setSidebar(false)
    requestAnimationFrame(focusComposer)
  })
  useEffect(() => connect(setConnection, undefined, () => setUnsupported(true)), [attempt])
  useEffect(() => {
    const resize = () => {
      setCompact(narrow.matches)
      setSidebar(!narrow.matches)
    }
    narrow.addEventListener('change', resize)
    return () => narrow.removeEventListener('change', resize)
  }, [])

  function show(page: 'providers' | 'settings') {
    previousFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setModal(page)
  }

  function close() {
    setModal(undefined)
    requestAnimationFrame(() => {
      const previous = previousFocus.current
      if (previous?.isConnected && previous !== document.body) previous.focus({ preventScroll: true })
      else focusComposer()
    })
  }

  function toggleSidebar() {
    setSidebar(!sidebar)
    requestAnimationFrame(() => {
      if (!sidebar && compact) document.querySelector<HTMLElement>('aside header button')?.focus()
      else if (!document.activeElement || document.activeElement === document.body) {
        if (chat) focusComposer()
        else document.querySelector<HTMLElement>('main button, aside header button')?.focus()
      }
    })
  }

  const handleKey = useEffectEvent((e: KeyboardEvent) => {
    if (e.defaultPrevented || composing(e) || modal || document.querySelector('dialog[open]')) return
    if (e.key === 'Escape' && !e.repeat) {
      if (compact && sidebar) toggleSidebar()
      else if (chat?.sync.kind === 'turn' && !(e.target instanceof HTMLSelectElement)) void composer.stop()
      return
    }
    const action = shortcut(e, mac)
    if (!action) return
    e.preventDefault()
    if (action === 'sidebar') toggleSidebar()
    if (action === 'newChat' && workspace) newChat(workspace.id)
    if (action === 'folder' && settings) void pick()
    if (action === 'settings') show('settings')
    if (action === 'composer') {
      if (compact) setSidebar(false)
      requestAnimationFrame(focusComposer)
    }
  })
  useEffect(() => {
    const listener = (e: KeyboardEvent) => handleKey(e)
    window.addEventListener('keydown', listener)
    return () => window.removeEventListener('keydown', listener)
  }, [])

  function reconnect() {
    setConnection({ state: 'connecting' })
    setAttempt(value => value + 1)
  }

  const toggle = <button className="icon" aria-expanded={sidebar} aria-label={navigation.toggleSidebar}
    title={navigation.toggleSidebar} onClick={toggleSidebar}><Icon name="panel" size={20} /></button>
  const manage = () => show('providers')
  const settingsButton = <button className="icon settings-button" aria-label={preferences.title}
    title={preferences.title} onClick={() => show('settings')}><Icon name="settings" size={19} /></button>
  const newChat = (workspaceId: string) => select({ kind: 'new', workspaceId })
  return (
    <>
      {sidebar && <>
        <button className="backdrop" tabIndex={-1} aria-label={actions.close} onClick={toggleSidebar} />
        <aside>
          <header><img src={logo} alt="" width="26" height="26" />Relay{toggle}</header>
          <button className="row create" onClick={() => workspace && newChat(workspace.id)} disabled={!workspace || switching}>
            <Icon name="compose" />{messages.chat.newChat}
          </button>
          <nav inert={switching}>
            <div className="section-heading">{navigation.workspacesHeading}
              <button className="icon" title={navigation.addWorkspace} aria-label={navigation.addWorkspace}
                onClick={pick} disabled={!settings || switching}><Icon name="plus" size={17} /></button>
            </div>
            {settings?.workspaces.map(w => (
              <section className="folder" key={w.id}>
                <div className="folder-row">
                  <button className="row" title={w.path} onClick={() => select({ kind: 'workspace', workspaceId: w.id })}>
                    <Icon name="folder" /><span className="clip">{folderName(w)}</span>
                  </button>
                  <button className="icon" title={messages.chat.newChat} aria-label={messages.chat.newChat + ' · ' + folderName(w)}
                    onClick={() => newChat(w.id)}><Icon name="plus" size={16} /></button>
                </div>
                {chats.filter(c => c.workspaceId === w.id).map(c =>
                  <ChatRow key={c.id} chat={c} selected={chat?.id === c.id}
                    provider={settings.providers.find(p => p.id === c.providerId)?.name
                      ?? (opensNewChat(c) ? providerSettings.unavailableProviderLabel : undefined)}
                    select={() => select({ kind: 'chat', chat: c })} />
                )}
              </section>
            ))}
          </nav>
          <footer>
            <div className="side-controls">
              <button className="row" onClick={manage} disabled={!settings || switching}>
                <Icon name="layers" />{providerSettings.title}
              </button>
              {settingsButton}
            </div>
            <div className="status" role="status" data-state={connection.state}
              title={connection.state === 'ready' ? messages.connection.status.ready + ' · ' + connection.platform : undefined}>
              {connection.state === 'ready' ? 'Codex ' + connection.version : messages.connection.status[connection.state]}
              {connection.state === 'ready' && !chats.some(c => c.sync.kind === 'turn') &&
                <button className="icon" aria-label={messages.connection.reconnect}
                  title={messages.connection.reconnect} onClick={reconnect}>
                  <Icon name="refresh" size={15} />
                </button>}
            </div>
          </footer>
        </aside>
      </>}
      <main inert={compact && sidebar}>
        <header>
          {!sidebar && toggle}
          {workspace ? <><Icon name="folder" size={17} /><span className="clip" title={workspace.path}>{folderName(workspace)}</span></> : !sidebar && 'Relay'}
          <div className="header-actions">
            {chat && <PermissionStatus policy={connection.state === 'ready' ? chat.policy : undefined} />}
            {!sidebar && <button className="icon" aria-label={providerSettings.title} title={providerSettings.title}
              disabled={!settings || switching} onClick={manage}><Icon name="layers" /></button>}
            {!sidebar && settingsButton}
          </div>
        </header>
        {unsupported && <Notice message={messages.approvals.unsupportedRequest}
          label={actions.close} action={() => setUnsupported(false)} />}
        {connection.state === 'failed' &&
          <Notice message={connectionErrors[connection.reason]} label={actions.retry} action={reconnect} />}
        {error && (settings || connection.state !== 'failed') &&
          <Notice message={failures[error]} label={settings ? navigation.chooseFolder : actions.retry} action={settings ? pick : reload} />}
        {storage.saveError && <div className="notice" role="alert">{messages.drafts.saveError}
          <button onClick={storage.save}>{actions.retry}</button>
          <button onClick={desktop.discardAndClose}>{messages.drafts.closeWithoutSaving}</button>
        </div>}
        {storage.listError && connection.state === 'ready' &&
          <Notice message={messages.history.loadChatListError} label={messages.history.retryLoading} action={storage.reloadList} />}
        {settings && (!chat || (!settings.providers.length && !opensNewChat(chat))
          ? <Welcome workspace={!!chat} choose={chat ? manage : pick} disabled={switching} />
          : <ChatView key={chat.id} chat={chat} providers={settings.providers}
              composer={composer} history={history} newChat={() => newChat(chat.workspaceId)} />)}
      </main>
      {modal === 'providers' && settings &&
        <Providers providers={settings.providers} onChange={accept} onClose={close} />}
      {modal === 'settings' && <PreferencesDialog options={options} close={close} />}
    </>
  )
}

createRoot(document.getElementById('root')!).render(<App />)
