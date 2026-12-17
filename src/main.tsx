import { useEffect, useRef, useState } from 'react'
import { createRoot } from 'react-dom/client'
import { apply, blank, folderName, start, withProviders, type Chat } from './chats'
import { ChatView } from './ChatView'
import { connect, type Connection } from './connection'
import { desktop, problem, type Settings, type Problem, type Provider } from './desktop'
import { Icon } from './Icon'
import { language, messages as m, failures } from './i18n'
import { Providers } from './Providers'
import logo from './relay.svg'
import './style.css'

document.documentElement.lang = language
const narrow = window.matchMedia('(max-width: 720px)')

function Welcome({ workspace, choose, disabled }: { workspace: boolean; choose: () => void; disabled: boolean }) {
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
      <h1>{workspace ? m.setup : m.welcome}</h1>
      <p>{workspace ? m.setupHint : m.workspaceHint}</p>
      <button className="primary" disabled={disabled} onClick={choose}>
        <Icon name={workspace ? 'plus' : 'folder'} />{workspace ? m.add : m.choose}
      </button>
    </section>
  )
}

function App() {
  const [settings, setSettings] = useState<Settings>()
  const [loadingError, setLoadingError] = useState<Problem>()
  const [folderError, setFolderError] = useState<Problem>()
  const [picking, setPicking] = useState(false)
  const [managing, setManaging] = useState(false)
  const [sidebar, setSidebar] = useState(!narrow.matches)
  const [attempt, setAttempt] = useState(0)
  const [connection, setConnection] = useState<Connection>({ state: 'connecting' })
  const [chats, setChats] = useState<Chat[]>([])
  const [active, setActive] = useState(0)
  const sequence = useRef(0)
  const chat = chats.find(c => c.id === active)
  const workspace = settings?.workspaces.find(w => w.id === chat?.workspaceId)
  useEffect(() => connect(setConnection), [attempt])
  useEffect(() => { void loadSettings() }, [])

  function reconnect() {
    setConnection({ state: 'connecting' })
    setAttempt(value => value + 1)
  }

  async function loadSettings() {
    setLoadingError(undefined)
    try {
      const saved = await desktop.settings()
      setSettings(saved)
      const last = saved.workspaces.at(-1)
      if (last) newChat(last.id, saved.providers[0])
    } catch (reason) {
      setLoadingError(problem(reason))
    }
  }

  function focusChat(id: number) {
    setActive(id)
    setFolderError(undefined)
    if (narrow.matches) setSidebar(false)
  }

  function newChat(workspaceId: string, provider = settings?.providers[0]) {
    const next = blank(++sequence.current, workspaceId, provider)
    setChats(list => [next, ...list])
    focusChat(next.id)
  }

  function openFolder(id: string) {
    const existing = chats.find(c => c.workspaceId === id)
    if (existing) focusChat(existing.id)
    else newChat(id)
  }

  async function pick() {
    setPicking(true)
    setFolderError(undefined)
    try {
      const folder = await desktop.pickWorkspace()
      if (!folder) return
      setSettings(s => s && !s.workspaces.some(w => w.id === folder.id)
        ? { ...s, workspaces: [...s.workspaces, folder] } : s)
      openFolder(folder.id)
    } catch (reason) {
      setFolderError(problem(reason))
    } finally {
      setPicking(false)
    }
  }

  function updateProviders(providers: Provider[]) {
    setSettings(s => s && { ...s, providers })
    setChats(list => list.map(c => withProviders(c, providers)))
  }

  function change(id: number, update: (chat: Chat) => Chat) {
    setChats(list => list.map(c => c.id === id ? update(c) : c))
  }

  function send() {
    if (!chat?.providerId || !chat.model || connection.state !== 'ready') return
    const attempt = ++sequence.current
    const next = start(chat, attempt)
    if (next === chat) return
    change(chat.id, () => next)
    void desktop.send({
      workspaceId: chat.workspaceId, providerId: chat.providerId,
      model: chat.model, threadId: chat.threadId, text: chat.draft,
    }, event => change(chat.id, c => apply(c, attempt, event)))
  }

  const toggle = <button className="icon" aria-expanded={sidebar} aria-label={m.toggleSidebar}
    title={m.toggleSidebar} onClick={() => setSidebar(!sidebar)}><Icon name="panel" size={20} /></button>
  const manage = () => setManaging(true)
  return (
    <>
      {sidebar && <>
        <button className="backdrop" aria-label={m.close} onClick={() => setSidebar(false)} />
        <aside>
          <header><img src={logo} alt="" width="26" height="26" />Relay{toggle}</header>
          <button className="row create" onClick={() => workspace && newChat(workspace.id)} disabled={!workspace}>
            <Icon name="compose" />{m.newChat}
          </button>
          <nav>
            <div className="section-heading">{m.workspaces}
              <button className="icon" title={m.addWorkspace} aria-label={m.addWorkspace}
                onClick={pick} disabled={!settings || picking}><Icon name="plus" size={17} /></button>
            </div>
            {settings?.workspaces.map(w => (
              <section className="folder" key={w.id}>
                <div className="folder-row">
                  <button className="row" title={w.path} onClick={() => openFolder(w.id)}>
                    <Icon name="folder" /><span className="clip">{folderName(w)}</span>
                  </button>
                  <button className="icon" title={m.newChat} aria-label={m.newChat + ' · ' + folderName(w)}
                    onClick={() => newChat(w.id)}><Icon name="plus" size={16} /></button>
                </div>
                {chats.filter(c => c.workspaceId === w.id).map(c =>
                  <button key={c.id} className="row chat" aria-current={active === c.id}
                    onClick={() => focusChat(c.id)}>
                    <span className="clip">{c.exchanges[0]?.text.trim() || m.newChat}</span>
                  </button>
                )}
              </section>
            ))}
          </nav>
          <footer>
            <button className="row" onClick={manage} disabled={!settings}><Icon name="sliders" />{m.providers}</button>
            <div className="status" role="status" data-state={connection.state}
              title={connection.state === 'ready' ? m.ready + ' · ' + connection.platform : undefined}>
              {connection.state === 'ready' ? 'Codex ' + connection.version : m[connection.state]}
              {connection.state === 'ready' && !chats.some(c => c.pending || c.threadId) &&
                <button className="icon" aria-label={m.reconnect} title={m.reconnect} onClick={reconnect}>
                  <Icon name="refresh" size={15} />
                </button>}
            </div>
          </footer>
        </aside>
      </>}
      <main>
        <header>
          {!sidebar && toggle}
          {workspace ? <><Icon name="folder" size={17} /><span className="clip" title={workspace.path}>{folderName(workspace)}</span></> : !sidebar && 'Relay'}
          {!sidebar && <button className="icon" aria-label={m.providers} title={m.providers}
            disabled={!settings} onClick={manage}><Icon name="sliders" /></button>}
        </header>
        {connection.state === 'failed' && <div className="notice" role="alert">{m[connection.reason]}
          <button onClick={reconnect}>{m.retry}</button>
        </div>}
        {loadingError && connection.state !== 'failed' &&
          <div className="notice" role="alert">{failures[loadingError]}<button onClick={loadSettings}>{m.retry}</button></div>}
        {folderError &&
          <div className="notice" role="alert">{failures[folderError]}<button onClick={pick}>{m.choose}</button></div>}
        {settings && (!chat || (!settings.providers.length && !chat.threadId && !chat.pending)
          ? <Welcome workspace={!!chat} choose={chat ? manage : pick} disabled={picking} />
          : <ChatView key={chat.id} chat={chat} providers={settings.providers} ready={connection.state === 'ready'}
              update={patch => change(chat.id, c => ({ ...c, ...patch, error: undefined }))}
              send={send} newChat={() => newChat(chat.workspaceId)} />)}
      </main>
      {managing && settings &&
        <Providers providers={settings.providers} onChange={updateProviders} onClose={() => setManaging(false)} />}
    </>
  )
}

createRoot(document.getElementById('root')!).render(<App />)
