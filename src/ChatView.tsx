import { useLayoutEffect, useRef } from 'react'
import type { Chat } from './chats'
import type { Provider } from './desktop'
import { Icon } from './Icon'
import { messages as m, failures } from './i18n'
import logo from './relay.svg'

type Props = {
  chat: Chat
  providers: Provider[]
  ready: boolean
  update: (patch: Partial<Pick<Chat, 'draft' | 'providerId' | 'model'>>) => void
  send: () => void
  newChat: () => void
}

export function ChatView({ chat, providers, ready, update, send, newChat }: Props) {
  const scroll = useRef<HTMLDivElement>(null)
  const follow = useRef(true)
  const field = useRef<HTMLTextAreaElement>(null)
  const provider = providers.find(p => p.id === chat.providerId)
  const available = provider && chat.model && provider.models.includes(chat.model)
  const locked = Boolean(chat.threadId || chat.pending)
  const canSend = Boolean(ready && available && !chat.pending && chat.draft.trim())
  useLayoutEffect(() => {
    const el = scroll.current
    if (el && follow.current) el.scrollTop = el.scrollHeight
  }, [chat.exchanges, chat.pending])
  useLayoutEffect(() => {
    const el = field.current
    if (el) {
      el.style.height = 'auto'
      el.style.height = el.scrollHeight + 'px'
    }
  }, [chat.draft])

  return <>
    <div className="messages" ref={scroll} onScroll={e => {
      const el = e.currentTarget
      follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48
    }}>
      {!chat.exchanges.length ? <h1>{m.greeting}</h1> : (
        <div className="history column" role="log">
          {chat.exchanges.map(({ text, items, error }, i) => (
            <article key={i}>
              <div className="user">{text}</div>
              <div className="reply">
                <img src={logo} alt="Relay" width="26" height="26" />
                <div>
                  {items.map(item => <div key={item.id}>{item.text}</div>)}
                  {chat.pending && i === chat.exchanges.length - 1 &&
                    <span className="pending" role="status" aria-label={m.pending}>•••</span>}
                  {error && <p role="alert" className="error">{failures[error]}</p>}
                </div>
              </div>
            </article>
          ))}
        </div>
      )}
    </div>
    <div className="bottom column">
      {chat.error && <div role="alert" className="error">{failures[chat.error]}</div>}
      {locked && !available ? (
        <div className="notice">{m.unavailable}<button className="primary" onClick={newChat}>{m.newChat}</button></div>
      ) : (
        <div className="composer">
          <textarea ref={field} value={chat.draft} readOnly={Boolean(chat.pending)}
            autoFocus aria-label={m.placeholder} placeholder={m.placeholder} rows={1}
            onChange={e => update({ draft: e.target.value })}
            onKeyDown={e => {
              if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return
              e.preventDefault()
              if (canSend && !e.repeat) send()
            }} />
          <div className="tools">
            <label className="choice" title={provider?.baseUrl}>
              <Icon name="layers" size={16} /><span className="clip">{provider?.name ?? m.provider}</span>
              {!locked && <Icon name="down" size={14} />}
              <select aria-label={m.provider} value={provider?.id ?? ''} disabled={locked}
                onChange={e => {
                  const next = providers.find(p => p.id === e.target.value)!
                  update({ providerId: next.id, model: next.models[0] })
                }}>
                {!provider && <option value="" disabled>{m.provider}</option>}
                {providers.map(p => <option value={p.id} key={p.id}>{p.name} · {p.baseUrl}</option>)}
              </select>
            </label>
            <label className="choice">
              <span className="clip">{available ? chat.model : m.model}</span>
              {!locked && <Icon name="down" size={14} />}
              <select aria-label={m.model} value={available ? chat.model : ''} disabled={locked || !provider}
                onChange={e => update({ model: e.target.value })}>
                {!available && <option value="" disabled>{m.model}</option>}
                {provider?.models.map(name => <option key={name}>{name}</option>)}
              </select>
            </label>
            <button aria-label={m.send} title={m.send} className="primary send" disabled={!canSend}
              onClick={() => { field.current?.focus(); send() }}><Icon name="up" size={21} /></button>
          </div>
        </div>
      )}
    </div>
  </>
}
