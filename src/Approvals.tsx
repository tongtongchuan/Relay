import { useRef, useState } from 'react'
import { problem, type Policy, type Prompt, type Problem, type desktop } from './desktop'
import { Dialog } from './Dialog'
import { Icon } from './Icon'
import { useTranslations } from './i18n'

function policyLabel(labels: Record<string, string>, code: string) {
  return Object.hasOwn(labels, code) ? labels[code] : code
}

export function PermissionStatus({ policy }: { policy?: Policy }) {
  const { messages: { actions, policy: text } } = useTranslations()
  const [open, setOpen] = useState(false)
  const close = () => setOpen(false)
  const sandbox = policy?.sandbox.type
  const summary = sandbox ? policyLabel(text.sandbox, sandbox) : text.pending
  const rule = policy?.approvalPolicy
  // Codex sends simple policies as strings and configurable policies as tagged objects.
  const code = typeof rule === 'string' ? rule : Object.keys(rule ?? {})[0]
  return <>
    <button className="permission-status" title={text.title} onClick={() => setOpen(true)}
      aria-label={text.title + ' · ' + summary}>
      <Icon name="shield" size={16} /><span className="clip">{summary}</span>
    </button>
    {open && <Dialog className="policy" aria-labelledby="policy-heading" onDismiss={close}>
      <header>
        <h2 id="policy-heading">{text.title}</h2>
        <button className="icon" aria-label={actions.close} onClick={close}><Icon name="close" /></button>
      </header>
      {policy ? <>
        <dl>
          <div><dt>{text.sandboxLabel}</dt><dd>{summary}</dd></div>
          <div><dt>{text.approvalLabel}</dt><dd>{code ? policyLabel(text.approval, code) : text.pending}</dd></div>
          {policy.reviewer && <div><dt>{text.reviewerLabel}</dt><dd>{policy.reviewer}</dd></div>}
        </dl>
        <details><summary>{text.details}</summary><pre>{JSON.stringify(policy, null, 2)}</pre></details>
      </> : <p>{text.pendingHint}</p>}
    </Dialog>}
  </>
}

type Props = { attempt: number; prompt: Prompt; decide: typeof desktop.decide }

export function Approval({ attempt, prompt, decide }: Props) {
  const { messages: { approvals: text }, failures } = useTranslations()
  const [error, setError] = useState<Problem>()
  const [pending, setPending] = useState(false)
  const submitted = useRef(false)
  const { kind, grantRoot, token } = prompt

  async function respond(allow: boolean) {
    if (submitted.current) return
    submitted.current = true
    setPending(true)
    setError(undefined)
    try {
      await decide(attempt, token, allow)
    } catch (reason) {
      const failure = problem(reason)
      setError(failure)
      setPending(false)
      submitted.current = failure === 'expiredApproval'
    }
  }

  return <section className="approval" aria-labelledby={'approval-' + token}>
    <h3 id={'approval-' + token} role="status"><Icon name="shield" />{text.headings[kind]}</h3>
    <div className="scope" tabIndex={0}>
      {prompt.reason && <p>{prompt.reason}</p>}
      {prompt.environment && <p>{text.environmentLabel} · <bdi>{prompt.environment}</bdi></p>}
      {prompt.cwd && <p>{text.folderLabel} · <bdi>{prompt.cwd}</bdi></p>}
      {grantRoot && <p className="error">{text.grantRootWarning} <bdi>{grantRoot}</bdi></p>}
      <pre dir="ltr">{prompt.details}</pre>
      {kind === 'permissions' && <p>{text.turnHint}</p>}
      {kind === 'command' && <p>{text.commandHint}</p>}
    </div>
    {error && <p role="alert" className="error">{failures[error]}</p>}
    <footer>
      {pending && <span role="status">{text.submitting}</span>}
      <button disabled={pending || error === 'expiredApproval'} onClick={() => respond(false)}>{prompt.cancelTurn ? text.cancelTurn : text.decline}</button>
      <button className="primary" disabled={pending || error === 'expiredApproval'} onClick={() => respond(true)}>
        {kind === 'permissions' ? text.allowTurn : grantRoot ? text.allowRoot : text.allowOnce}
      </button>
    </footer>
  </section>
}
