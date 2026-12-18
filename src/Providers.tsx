import { useEffect, useRef, useState, type SubmitEvent } from 'react'
import { desktop, problem, type Problem, type Provider, type Settings } from './desktop'
import { Icon } from './Icon'
import { useTranslations } from './i18n'

type Props = {
  providers: Provider[]
  onChange: (settings: Settings) => void
  onClose: () => void
}

export function Providers({ providers, onChange, onClose }: Props) {
  const { failures, messages: { actions, providerSettings, providerForm } } = useTranslations()
  const [models, setModels] = useState('')
  const dialog = useRef<HTMLDialogElement>(null)
  const [page, setPage] = useState<'list' | 'form' | 'remove'>(providers.length ? 'list' : 'form')
  const [current, setCurrent] = useState<Provider>()
  const [error, setError] = useState<Problem>()
  const [busy, setBusy] = useState(false)
  useEffect(() => { dialog.current?.showModal() }, [])

  function edit(provider?: Provider) {
    setCurrent(provider)
    setModels(provider?.models.join(', ') ?? '')
    setPage('form')
    setError(undefined)
  }

  function back() {
    if (page === 'remove') setPage('form')
    else if (providers.length) setPage('list')
    else onClose()
    setError(undefined)
  }

  async function makeDefault(id: string) {
    setError(undefined)
    setBusy(true)
    try {
      onChange(await desktop.defaultProvider(id))
    } catch (reason) {
      setError(problem(reason))
    } finally {
      setBusy(false)
    }
  }

  async function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setBusy(true)
    setError(undefined)
    try {
      if (page === 'remove' && current) {
        onChange(await desktop.removeProvider(current.id))
      } else {
        const data = new FormData(event.currentTarget)
        const field = (name: string) => String(data.get(name) ?? '')
        onChange(await desktop.saveProvider({
          id: current?.id,
          name: field('name'),
          baseUrl: field('url'),
          models: models.split(','),
          textOnlyModels: data.getAll('textOnly').map(String),
          key: field('key') || undefined,
        }))
      }
      onClose()
    } catch (reason) {
      setError(problem(reason))
      setBusy(false)
    }
  }

  const title = page === 'list' ? providerSettings.title
    : page === 'remove' ? providerSettings.removeProvider
    : current ? providerSettings.editProvider : providerSettings.addProvider
  return (
    <dialog ref={dialog} aria-labelledby="dialog-title" onCancel={e => {
      e.preventDefault()
      if (!busy) onClose()
    }}>
      <header>
        {page !== 'list' && providers.length > 0 &&
          <button className="icon" aria-label={actions.back} onClick={back} disabled={busy}><Icon name="back" /></button>}
        <h2 id="dialog-title">{title}</h2>
        <button className="icon" aria-label={actions.close} onClick={onClose} disabled={busy}><Icon name="close" /></button>
      </header>
      {page === 'list' ? (
        <section className="providers">
          {providers.map((p, i) => (
            <div className="provider-entry" key={p.id}>
              <button className="row" disabled={busy} onClick={() => edit(p)}>
                <Icon name="layers" />
                <span className="clip">{p.name}<small className="clip">{p.baseUrl}</small></span>
                <Icon name="right" size={16} />
              </button>
              {i === 0 ? <span className="default-label">{providerSettings.defaultBadge}</span>
                : <button className="text-button" disabled={busy} onClick={() => makeDefault(p.id)}
                    aria-label={providerSettings.setAsDefault + ' · ' + p.name}>{providerSettings.setAsDefault}</button>}
            </div>
          ))}
          {error && <div className="error" role="alert">{failures[error]}</div>}
          <button className="primary" disabled={busy} onClick={() => edit()}><Icon name="plus" />{providerSettings.addProvider}</button>
        </section>
      ) : (
        <form autoComplete="off" onSubmit={submit}>
          {page === 'remove' ? <div>
            <strong>{current?.name}</strong>
            <p>{providerSettings.removeProviderWarning}</p>
          </div> : <>
            <label>{providerForm.nameLabel}
              <input name="name" required placeholder={providerForm.namePlaceholder} defaultValue={current?.name} />
            </label>
            <label>{providerForm.baseUrlLabel}
              <input name="url" required type="url" spellCheck={false} placeholder="https://api.example.com/v1"
                defaultValue={current?.baseUrl} />
              <small>{providerForm.baseUrlSecurityHint}</small>
              {current && <small>{providerForm.baseUrlChangeWarning}</small>}
            </label>
            <label>{providerForm.apiKeyLabel}
              <input name="key" type="password" required={!current} autoComplete="new-password"
                placeholder={current ? providerForm.existingApiKeyPlaceholder : 'sk-…'} />
              <small>{providerForm.apiKeyStorageHint}</small>
            </label>
            <label>{providerForm.modelIdsLabel}
              <input name="models" required spellCheck={false} placeholder="gpt-5, gpt-5-mini"
                value={models} onChange={e => setModels(e.target.value)} />
              <small>{providerForm.modelIdsHint}</small>
            </label>
            {models.trim() && <details className="text-models">
              <summary>{providerForm.textOnlyModelsLabel}</summary>
              <small>{providerForm.textOnlyModelsHint}</small>
              {[...new Set(models.split(',').map(id => id.trim()).filter(Boolean))].map(id =>
                <label key={id}><input type="checkbox" name="textOnly" value={id}
                  defaultChecked={current?.textOnlyModels?.includes(id)} />{id}</label>)}
            </details>}
          </>}
          {error && <div className="error" role="alert">{failures[error]}</div>}
          <footer>
            {page === 'form' && current &&
              <button type="button" className="danger" onClick={() => { setError(undefined); setPage('remove') }}
                disabled={busy}>{providerSettings.removeProvider}</button>}
            <button type="button" onClick={back} disabled={busy}>{actions.cancel}</button>
            <button className={page === 'remove' ? 'primary remove' : 'primary'} disabled={busy}>
              {page === 'remove' ? providerSettings.removeProvider : actions.save}
            </button>
          </footer>
        </form>
      )}
    </dialog>
  )
}
