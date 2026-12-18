import { useLayoutEffect, useRef } from 'react'
import { opensNewChat, selection, type Chat } from './chats'
import type { Provider } from './desktop'
import { Icon } from './Icon'
import { chatStatus, messages as m, failures } from './i18n'
import type { useWorkspaceChats } from './useWorkspaceChats'
import logo from './relay.svg'

type Props = {
  chat: Chat
  providers: Provider[]
  composer: ReturnType<typeof useWorkspaceChats>['composer']
  history: ReturnType<typeof useWorkspaceChats>['history']
  newChat: () => void
}

function Transcript({ chat, history }: Pick<Props, 'chat' | 'history'>) {
  const scroll = useRef<HTMLDivElement>(null)
  const follow = useRef(true)
  const anchor = useRef<{ height: number; first?: string } | null>(null)
  useLayoutEffect(() => {
    const el = scroll.current
    if (!el) return
    const first = chat.exchanges[0]?.turnId
    if (anchor.current && first !== anchor.current.first) {
      el.scrollTop += el.scrollHeight - anchor.current.height
      anchor.current = null
    } else if (follow.current) {
      el.scrollTop = el.scrollHeight
    }
  }, [chat.exchanges, chat.sync.kind, history.loadingOlder])

  function earlier() {
    if (scroll.current) {
      anchor.current = { height: scroll.current.scrollHeight, first: chat.exchanges[0]?.turnId }
      follow.current = false
    }
    history.loadOlder()
  }

  return (
    <div className="messages" ref={scroll} onScroll={e => {
      const el = e.currentTarget
      follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48
    }}>
      {chat.sync.kind === 'history' && !chat.sync.error && !chat.exchanges.length &&
        <p className="loading" role="status">{m.historyLoading}</p>}
      {chat.sync.kind === 'ready' && !chat.exchanges.length && <h1>{m.greeting}</h1>}
      {!!chat.exchanges.length && (
        <div className="history column" role="log">
          {chat.olderCursor && <div className="earlier">
            {history.olderError && <span role="alert">{m.olderError}</span>}
            <button className="text-button" disabled={history.loadingOlder} onClick={earlier}>
              {history.loadingOlder ? m.historyLoading : m.older}
            </button>
          </div>}
          {chat.exchanges.map(({ turnId, text, items, error, stopped }, i) => (
            <article key={turnId ?? i}>
              <div className="user">{text}</div>
              <div className="reply">
                <img src={logo} alt="" width="26" height="26" />
                <div>
                  {items.map(item => <div key={item.id}>{item.text}</div>)}
                  {chat.sync.kind === 'turn' && i === chat.exchanges.length - 1 &&
                    <span className="pending" role="status" aria-label={m.pending}>•••</span>}
                  {stopped && <p className="stopped">{chatStatus.stopped}</p>}
                  {error && <p role="alert" className="error">{failures[error]}</p>}
                </div>
              </div>
            </article>
          ))}
        </div>
      )}
    </div>
  )
}

export function ChatView({ chat, providers, composer, history, newChat }: Props) {
  const { update, chooseProvider, send, stop, retry } = composer
  const field = useRef<HTMLTextAreaElement>(null)
  const { provider, model } = selection(chat, providers)
  const bound = opensNewChat(chat)
  const turn = chat.sync.kind === 'turn' ? chat.sync : undefined
  const stopping = turn?.stop === 'requested'
  useLayoutEffect(() => {
    const el = field.current
    if (el) {
      el.style.height = 'auto'
      el.style.height = el.scrollHeight + 'px'
    }
  }, [chat.draft])

  return <>
    <Transcript chat={chat} history={history} />
    <div className="bottom column">
      {chat.sync.kind === 'history' && chat.sync.error && <div className="notice" role="alert">
        {m.historyError}<button onClick={history.reloadHistory}>{m.retryHistory}</button>
      </div>}
      {chat.sync.kind === 'history' && chat.sync.activity && <div className="notice" role="status">
        {chat.sync.activity === 'unconfirmed' ? m.unconfirmed : chatStatus[chat.sync.activity]}
        <button onClick={history.reloadHistory}>{m.checkAgain}</button>
      </div>}
      {turn?.stop === 'failed' && <p className="error" role="alert">{m.stopFailed}</p>}
      {chat.error && <p className="error" role="alert">{failures[chat.error]}</p>}
      {retry && <button className="text-button retry" onClick={retry}><Icon name="refresh" size={15} />{m.retryTurn}</button>}
      {!provider && bound && <div className="notice">{m.unavailable}<button onClick={newChat}>{m.newChat}</button></div>}
      {provider && !model && <div className="notice">{m.missingModel}</div>}
      <div className="composer">
        <textarea ref={field} value={chat.draft} readOnly={Boolean(turn)}
          autoFocus aria-label={m.placeholder} placeholder={m.placeholder} rows={1}
          onChange={e => update({ draft: e.target.value })}
          onKeyDown={e => {
            if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return
            e.preventDefault()
            if (!e.repeat) send?.()
          }} />
        <div className="tools">
          <label className="choice" title={bound ? m.newProviderHint : provider?.baseUrl}>
            <Icon name="layers" size={16} />
            <span className="clip">{provider?.name ?? (bound ? m.retired : m.provider)}</span>
            <Icon name="down" size={14} />
            <select aria-label={m.provider} value={provider?.id ?? ''} disabled={!providers.length}
              onChange={e => chooseProvider(e.target.value)}>
              {!provider && <option value="" disabled>{bound ? m.retired : m.provider}</option>}
              {providers.map(p => <option value={p.id} key={p.id}>
                {bound && provider?.id !== p.id ? m.newWithProvider + ' ' : ''}{p.name} · {p.baseUrl}
              </option>)}
            </select>
          </label>
          <label className="choice">
            <span className="clip">{model ?? chat.model ?? m.model}</span>
            <Icon name="down" size={14} />
            <select aria-label={m.model} value={model ?? ''} disabled={!!turn || !provider}
              onChange={e => update({ model: e.target.value })}>
              {!model && <option value="" disabled>{chat.model ?? m.model}</option>}
              {provider?.models.map(name => <option key={name}>{name}</option>)}
            </select>
          </label>
          {turn ? <>
            {stopping && <span className="stopped" role="status">{chatStatus.stopping}</span>}
            <button className="primary send stop" disabled={stopping} title={m.stop}
              aria-label={m.stop} onClick={stop}><Icon name="stop" size={18} /></button>
          </> : <button className="primary send" title={m.send} aria-label={m.send} disabled={!send}
            onClick={() => { field.current?.focus(); send?.() }}><Icon name="up" size={21} /></button>}
        </div>
      </div>
    </div>
  </>
}
