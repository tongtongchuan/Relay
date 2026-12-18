import { lazy, memo, Suspense, useDeferredValue, useRef, useState, type ReactNode } from 'react'
import Markdown, { type Components } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { desktop } from './desktop'
import { Dialog } from './Dialog'
import { Icon } from './Icon'
import { useTranslations } from './i18n'
import { webAddress } from './links'

const Highlight = lazy(() => import('./Highlight'))

export function Copy({ text, code }: { text: string; code?: boolean }) {
  const { messages: { transcript: labels } } = useTranslations()
  const [result, setResult] = useState<'copied' | 'copyError'>()
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  const label = result ? labels[result] : code ? labels.copyCode : labels.copyReply
  async function copy() {
    await desktop.copyText(text).then(() => setResult('copied'), () => setResult('copyError'))
    clearTimeout(timer.current)
    timer.current = setTimeout(() => setResult(undefined), 2200)
  }
  return <button className="copy icon" onClick={copy} title={label} aria-label={label}>
    <Icon name={result === 'copied' ? 'check' : 'copy'} size={15} />
    <span aria-live="polite">{code || result ? label : ''}</span>
  </button>
}

function Link({ address, children }: { address?: string; children: ReactNode }) {
  const [destination, setDestination] = useState<string>()
  const close = () => setDestination(undefined)
  const [failed, setFailed] = useState(false)
  const { messages: { transcript: text, actions } } = useTranslations()
  if (!address) return <>{children}</>
  return <>
    <button className="external" title={address} onClick={() => {
      setFailed(false)
      setDestination(address)
    }}>{children}<Icon name="external" size={13} /></button>
    {destination && <Dialog className="open-link" aria-label={text.openLinkTitle} onDismiss={close}>
      <h2>{text.openLinkTitle}</h2>
      <p>{text.openLinkWarning}</p>
      <code dir="ltr">{destination}</code>
      {failed && <p role="alert" className="error">{text.openError}</p>}
      <footer>
        <button onClick={close}>{actions.cancel}</button>
        <button className="primary" onClick={() => {
          void desktop.openLink(destination).then(close, () => setFailed(true))
        }}>{text.openLink}</button>
      </footer>
    </Dialog>}
  </>
}

const CodeBlock: NonNullable<Components['pre']> = function CodeBlock({ node, children }) {
  const { messages: { transcript } } = useTranslations()
  const element = node?.children[0]
  if (element?.type !== 'element' || element.children[0]?.type !== 'text') return <pre>{children}</pre>
  const code = element.children[0].value.replace(/\n$/, '')
  const language = /language-([\w+#.-]+)/.exec(String(element.properties.className))?.[1] ?? ''
  return <div className="code-block">
    <div className="code-heading"><span>{language || transcript.codeLabel}</span><Copy text={code} code /></div>
    <pre tabIndex={0}><code><Suspense fallback={code}>
      {language ? <Highlight code={code} language={language} /> : code}
    </Suspense></code></pre>
  </div>
}

const components: Components = {
  pre: CodeBlock,
  a: ({ href, children }) => <Link address={href}>{children}</Link>,
  img: ({ alt }) => <span>{alt}</span>,
  table: ({ children }) => <div className="table-scroll" tabIndex={0}><table>{children}</table></div>,
}

const Body = memo(function Body({ text }: { text: string }) {
  return <div className="markdown"><Markdown skipHtml urlTransform={webAddress}
    remarkPlugins={[remarkGfm]} components={components}>{text}</Markdown></div>
})

export function Reply({ text }: { text: string }) {
  return <Body text={useDeferredValue(text)} />
}
