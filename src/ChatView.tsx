import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from 'react'
import { opensNewChat, selection, type Chat } from './chats'
import { desktop, type Provider } from './desktop'
import { Icon } from './Icon'
import { useTranslations } from './i18n'
import { Approval } from './Approvals'
import { ImagePicker, Images } from './Images'
import { Transcript } from './Transcript'
import { sendOnEnter } from './shortcuts'
import type { useWorkspaceChats } from './useWorkspaceChats'

type Props = {
  chat: Chat
  providers: Provider[]
  composer: ReturnType<typeof useWorkspaceChats>['composer']
  history: ReturnType<typeof useWorkspaceChats>['history']
  newChat: () => void
}

export function ChatView({ chat, providers, composer, history, newChat }: Props) {
  const { messages, failures, chatStatus } = useTranslations()
  const composerText = messages.composer
  const { update, chooseProvider, send, stop, retry, attach, support } = composer
  const [dragging, setDragging] = useState(false)
  const field = useRef<HTMLTextAreaElement>(null)
  const { provider, model } = selection(chat, providers)
  const bound = opensNewChat(chat)
  const providerFallback = bound ? messages.providerSettings.unavailableProviderLabel : composerText.providerLabel
  const turn = chat.sync.kind === 'turn' ? chat.sync : undefined
  const stopping = turn?.stop === 'requested'
  const prompt = !stopping && turn?.prompts?.[0]
  const paste = useRef<ReturnType<typeof setTimeout>>(undefined)
  const drop = useEffectEvent((value: string) => {
    const allowed = !turn && !document.querySelector('dialog[open], main[inert]')
    setDragging(allowed && value === 'enter')
    if (allowed && value !== 'enter' && value !== 'leave') attach({ token: value })
  })
  useEffect(() => {
    let active = true
    const listener = desktop.onDrop(value => { if (active) drop(value) })
    return () => {
      active = false
      clearTimeout(paste.current)
      void listener.then(dispose => dispose())
    }
  }, [])
  useLayoutEffect(() => {
    const el = field.current
    if (el) {
      el.style.height = 'auto'
      el.style.height = el.scrollHeight + 'px'
    }
  }, [chat.draft])
  useLayoutEffect(() => {
    if (turn) clearTimeout(paste.current)
    if (document.activeElement === document.body && !document.querySelector('dialog[open], main[inert]')) {
      field.current?.focus({ preventScroll: true })
    }
  }, [turn?.attempt, prompt])

  return <>
    {dragging && <div className="drop-target"><Icon name="image" size={32} />{messages.images.dropHint}</div>}
    <Transcript chat={chat} history={history} />
    <div className="bottom column">
      {turn && prompt && <Approval key={prompt.token} attempt={turn.attempt} prompt={prompt} decide={composer.decide} />}
      {chat.sync.kind === 'history' && chat.sync.error && <div className="notice" role="alert">
        {messages.history.loadConversationError}<button onClick={history.reloadHistory}>{messages.history.retryLoading}</button>
      </div>}
      {chat.sync.kind === 'history' && chat.sync.activity && <div className="notice" role="status">
        {chat.sync.activity === 'unconfirmed' ? messages.history.unconfirmedReplyHint : chatStatus[chat.sync.activity]}
        <button onClick={history.reloadHistory}>{messages.history.checkReplyStatus}</button>
      </div>}
      {turn?.stop === 'failed' && <p className="error" role="alert">{composerText.stopReplyError}</p>}
      {chat.error && <p className="error" role="alert">{failures[chat.error]}</p>}
      {retry && <button className="text-button retry" onClick={retry}>
        <Icon name="refresh" size={15} />{composerText.retryMessage}
      </button>}
      {!provider && bound && <div className="notice">
        {composerText.providerUnavailableHint}<button onClick={newChat}>{messages.chat.newChat}</button>
      </div>}
      {provider && !model && <div className="notice">{composerText.modelUnavailableHint}</div>}
      {chat.pendingImages && <p role="status" className="image-hint">{messages.images.loading}</p>}
      {!!chat.images?.length && support !== true &&
        <p className={support === false ? 'error' : 'image-hint'} role="status">
          {support === false ? failures.textOnlyModel : messages.images.unknownSupportHint}
        </p>}
      <div className="composer">
        <Images ids={chat.images} remove={index => {
          update({ images: chat.images?.filter((_, i) => i !== index) })
          field.current?.focus()
        }} />
        <textarea ref={field} value={chat.draft} readOnly={Boolean(turn)}
          autoFocus aria-label={composerText.messagePlaceholder} placeholder={composerText.messagePlaceholder} rows={1}
          onChange={e => update({ draft: e.target.value })}
          onPaste={e => {
            clearTimeout(paste.current)
            const files = Array.from(e.clipboardData.files)
            if (files.length) {
              e.preventDefault()
              attach(files)
            } else if (!e.clipboardData.types.includes('text/plain')) {
              attach('clipboard')
            }
          }}
          onKeyDown={e => {
            // WebKitGTK may omit the paste event entirely for a bitmap.
            if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'v' && !e.repeat && !turn) {
              clearTimeout(paste.current)
              paste.current = setTimeout(() => attach('clipboard'), 100)
            }
            if (!sendOnEnter(e.nativeEvent)) return
            e.preventDefault()
            if (!e.repeat) send?.()
          }} />
        <div className="tools">
          <ImagePicker disabled={!!turn || !!chat.pendingImages || support === false}
            textOnly={support === false} attach={attach} />
          <label className="choice" title={bound ? composerText.switchProviderHint : provider?.baseUrl}>
            <Icon name="layers" size={16} />
            <span className="clip">{provider?.name ?? providerFallback}</span>
            <Icon name="down" size={14} />
            <select aria-label={composerText.providerLabel} value={provider?.id ?? ''} disabled={!providers.length}
              onChange={e => chooseProvider(e.target.value)}>
              {!provider && <option value="" disabled>{providerFallback}</option>}
              {providers.map(p => <option value={p.id} key={p.id}>
                {bound && provider?.id !== p.id ? composerText.newChatWithProviderPrefix + ' ' : ''}{p.name} · {p.baseUrl}
              </option>)}
            </select>
          </label>
          <label className="choice">
            <span className="clip">{model ?? chat.model ?? composerText.modelLabel}</span>
            <Icon name="down" size={14} />
            <select aria-label={composerText.modelLabel} value={model ?? ''} disabled={!!turn || !provider}
              onChange={e => update({ model: e.target.value })}>
              {!model && <option value="" disabled>{chat.model ?? composerText.modelLabel}</option>}
              {provider?.models.map(name => <option key={name}>{name}</option>)}
            </select>
          </label>
          {turn ? <>
            {stopping && <span className="stopped" role="status">{chatStatus.stopping}</span>}
            <button className="primary send stop" disabled={stopping} title={composerText.stopReply}
              aria-label={composerText.stopReply} onClick={stop}><Icon name="stop" size={18} /></button>
          </> : <button className="primary send" title={composerText.sendMessage} aria-label={composerText.sendMessage} disabled={!send}
            onClick={() => { field.current?.focus(); send?.() }}><Icon name="up" size={21} /></button>}
        </div>
      </div>
    </div>
  </>
}
