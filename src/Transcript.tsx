import { useLayoutEffect, useRef, useState } from 'react'
import type { Chat } from './chats'
import { Icon } from './Icon'
import { Images } from './Images'
import { useTranslations } from './i18n'
import { Copy, Reply } from './Markdown'
import type { useWorkspaceChats } from './useWorkspaceChats'
import logo from './relay.svg'

type Props = { chat: Chat; history: ReturnType<typeof useWorkspaceChats>['history'] }

export function Transcript({ chat, history }: Props) {
  const { messages, failures, chatStatus } = useTranslations()
  const content = useRef<HTMLDivElement>(null)
  const [away, setAway] = useState(false)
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

  useLayoutEffect(() => {
    const el = scroll.current
    if (!el || !content.current) return
    // Markdown, syntax highlighting and the composer can resize after a commit.
    const observer = new ResizeObserver(() => {
      if (follow.current) el.scrollTop = el.scrollHeight
    })
    observer.observe(el)
    observer.observe(content.current)
    return () => observer.disconnect()
  }, [!!chat.exchanges.length])

  function earlier() {
    if (scroll.current) {
      anchor.current = { height: scroll.current.scrollHeight, first: chat.exchanges[0]?.turnId }
      follow.current = false
    }
    history.loadOlder()
  }

  return (
    <div className="transcript">
      <div className="messages" ref={scroll} tabIndex={0} role="region" aria-label={messages.transcript.messagesLabel} onScroll={e => {
        const el = e.currentTarget
        follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 48
        setAway(!follow.current)
      }}>
        {chat.sync.kind === 'history' && !chat.sync.error && !chat.exchanges.length &&
          <p className="loading" role="status">{messages.history.loadingConversation}</p>}
        {chat.sync.kind === 'ready' && !chat.exchanges.length && <h1>{messages.chat.emptyGreeting}</h1>}
        {!!chat.exchanges.length && (
          <div className="history column" role="log" ref={content} aria-relevant="additions">
            {chat.olderCursor && <div className="earlier">
              {history.olderError && <span role="alert">{messages.history.loadEarlierMessagesError}</span>}
              <button className="text-button" disabled={history.loadingOlder} onClick={earlier}>
                {history.loadingOlder ? messages.history.loadingConversation : messages.history.loadEarlierMessages}
              </button>
            </div>}
            {chat.exchanges.map(({ turnId, text, images, items, error, stopped, unsupported }, i) => (
              <article key={turnId ?? i}>
                <div className="user"><Images ids={images} />{text}</div>
                <div className="reply">
                  <img src={logo} alt="" width="26" height="26" />
                  <div>
                    {items.map(item => <Reply key={item.id} text={item.text} />)}
                    {unsupported && <p role="alert" className="error">{messages.approvals.unsupportedRequest}</p>}
                    {chat.sync.kind === 'turn' && i === chat.exchanges.length - 1 &&
                      <span className="pending" role="status" aria-label={messages.chat.waitingForReply}>•••</span>}
                    {!!items.length && (chat.sync.kind !== 'turn' || i < chat.exchanges.length - 1) &&
                      <Copy text={items.map(item => item.text).join('\n\n')} />}
                    {stopped && <p className="stopped">{chatStatus.stopped}</p>}
                    {error && <p role="alert" className="error">{failures[error]}</p>}
                  </div>
                </div>
              </article>
            ))}
          </div>
        )}
      </div>
      {away && <button className="jump" aria-label={messages.transcript.jumpToBottom}
        title={messages.transcript.jumpToBottom} onClick={() => {
          follow.current = true
          if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight
          setAway(false)
        }}><Icon name="bottom" /></button>}
    </div>
  )
}
