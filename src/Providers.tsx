import { useEffect, useRef, useState, type SubmitEvent } from 'react'
import { desktop, problem, type Problem, type Provider } from './desktop'
import { Icon } from './Icon'
import { messages as m, failures } from './i18n'

type Props = {
  providers: Provider[]
  onChange: (providers: Provider[]) => void
  onClose: () => void
}

export function Providers({ providers, onChange, onClose }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [page, setPage] = useState<'list' | 'form' | 'remove'>(providers.length ? 'list' : 'form')
  const [current, setCurrent] = useState<Provider>()
  const [error, setError] = useState<Problem>()
  const [busy, setBusy] = useState(false)
  useEffect(() => { dialog.current?.showModal() }, [])

  function edit(provider?: Provider) {
    setCurrent(provider)
    setPage('form')
    setError(undefined)
  }

  function back() {
    if (page === 'remove') setPage('form')
    else if (providers.length) setPage('list')
    else onClose()
    setError(undefined)
  }

  async function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    setBusy(true)
    setError(undefined)
    try {
      if (page === 'remove' && current) {
        await desktop.removeProvider(current.id)
        onChange(providers.filter(p => p.id !== current.id))
      } else {
        const data = new FormData(event.currentTarget)
        const field = (name: string) => String(data.get(name) ?? '')
        const saved = await desktop.saveProvider({
          id: current?.id,
          name: field('name'),
          baseUrl: field('url'),
          models: field('models').split(','),
          key: field('key') || undefined,
        })
        onChange(current ? providers.map(p => p.id === current.id ? saved : p) : [...providers, saved])
      }
      onClose()
    } catch (reason) {
      setError(problem(reason))
      setBusy(false)
    }
  }

  const title = page === 'list' ? m.providers : page === 'remove' ? m.remove : current ? m.edit : m.add
  return (
    <dialog ref={dialog} aria-labelledby="dialog-title" onCancel={e => {
      e.preventDefault()
      if (!busy) onClose()
    }}>
      <header>
        {page !== 'list' && providers.length > 0 &&
          <button className="icon" aria-label={m.back} onClick={back} disabled={busy}><Icon name="back" /></button>}
        <h2 id="dialog-title">{title}</h2>
        <button className="icon" aria-label={m.close} onClick={onClose} disabled={busy}><Icon name="close" /></button>
      </header>
      {page === 'list' ? (
        <section className="providers">
          {providers.map(p => (
            <button className="row" key={p.id} onClick={() => edit(p)}>
              <Icon name="layers" />
              <span className="clip">{p.name}<small className="clip">{p.baseUrl}</small></span>
              <Icon name="right" size={16} />
            </button>
          ))}
          <button className="primary" onClick={() => edit()}><Icon name="plus" />{m.add}</button>
        </section>
      ) : (
        <form autoComplete="off" onSubmit={submit}>
          {page === 'remove' ? <div>
            <strong>{current?.name}</strong>
            <p>{m.deleteHint}</p>
          </div> : <>
            <label>{m.name}
              <input name="name" required placeholder={m.nameExample} defaultValue={current?.name} />
            </label>
            <label>{m.url}
              <input name="url" required type="url" spellCheck={false} placeholder="https://api.example.com/v1"
                defaultValue={current?.baseUrl} />
              <small>{m.urlHint}</small>
              {current && <small>{m.changeHint}</small>}
            </label>
            <label>{m.key}
              <input name="key" type="password" required={!current} autoComplete="new-password"
                placeholder={current ? m.keepKey : 'sk-…'} />
              <small>{m.keyHint}</small>
            </label>
            <label>{m.models}
              <input name="models" required spellCheck={false} placeholder="gpt-5, gpt-5-mini"
                defaultValue={current?.models.join(', ')} />
              <small>{m.modelsHint}</small>
            </label>
          </>}
          {error && <div className="error" role="alert">{failures[error]}</div>}
          <footer>
            {page === 'form' && current &&
              <button type="button" className="danger" onClick={() => { setError(undefined); setPage('remove') }}
                disabled={busy}>{m.remove}</button>}
            <button type="button" onClick={back} disabled={busy}>{m.cancel}</button>
            <button className={page === 'remove' ? 'primary remove' : 'primary'} disabled={busy}>
              {page === 'remove' ? m.remove : m.save}
            </button>
          </footer>
        </form>
      )}
    </dialog>
  )
}
