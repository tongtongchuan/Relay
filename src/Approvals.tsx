import { useRef, useState } from 'react'
import { problem, type Policy, type Prompt, type Problem, type desktop } from './desktop'
import { Icon } from './Icon'
import { useTranslations } from './i18n'

export function PermissionStatus({ policy }: { policy?: Policy }) {
  const { messages: { actions, policy: text } } = useTranslations()
  const dialog = useRef<HTMLDialogElement>(null)
  const sandbox = policy?.sandbox.type
  const summary = sandbox === 'readOnly' || sandbox === 'workspaceWrite' ||
    sandbox === 'dangerFullAccess' || sandbox === 'externalSandbox' ? text[sandbox] : sandbox ?? text.pending
  const rule = policy?.approvalPolicy
  const label = rule === 'on-request' ? text.onRequest : rule === 'never' ? text.never :
    rule === 'on-failure' ? text.onFailure : rule === 'untrusted' ? text.untrusted :
    typeof rule === 'string' ? rule : text.granular
  return <>
    <button className="permission-status" title={text.title} onClick={() => dialog.current?.showModal()}
      aria-label={text.title + ' · ' + summary}>
      <Icon name="shield" size={16} /><span className="clip">{summary}</span>
    </button>
    <dialog className="policy" ref={dialog} aria-labelledby="policy-heading">
      <header>
        <h2 id="policy-heading">{text.title}</h2>
        <button className="icon" aria-label={actions.close} onClick={() => dialog.current?.close()}><Icon name="close" /></button>
      </header>
      {policy ? <>
        <dl>
          <div><dt>{text.sandboxLabel}</dt><dd>{summary}</dd></div>
          <div><dt>{text.approvalLabel}</dt><dd>{label}</dd></div>
          {policy.reviewer && <div><dt>{text.reviewerLabel}</dt><dd>{policy.reviewer}</dd></div>}
        </dl>
        <details><summary>{text.details}</summary><pre>{JSON.stringify(policy, null, 2)}</pre></details>
      </> : <p>{text.pendingHint}</p>}
    </dialog>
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
