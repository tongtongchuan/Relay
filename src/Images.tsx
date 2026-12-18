import { useEffect, useRef, useState } from 'react'
import { desktop } from './desktop'
import { Icon } from './Icon'
import { useTranslations } from './i18n'
import { imageTypes } from './imageInput'

export function ImagePicker({ disabled, attach, textOnly }: { disabled: boolean; attach: (files: File[]) => void; textOnly: boolean }) {
  const { messages: { images }, failures } = useTranslations()
  const picker = useRef<HTMLInputElement>(null)
  return <>
    <input hidden type="file" multiple ref={picker} accept={imageTypes.join(',')}
      onChange={e => {
        attach(Array.from(e.target.files ?? []))
        e.target.value = ''
      }} />
    <button className="icon attach" disabled={disabled} aria-label={images.attach}
      title={textOnly ? failures.textOnlyModel : images.limitsHint}
      onClick={() => picker.current?.click()}><Icon name="image" size={20} /></button>
  </>
}

function Thumbnail({ id, position, remove }: { id: string; position: number; remove?: () => void }) {
  const { messages: { images, actions } } = useTranslations()
  const [url, setUrl] = useState<string | null>()
  const preview = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    let active = true
    void desktop.previewImage(id).then(value => {
      if (active) setUrl(value)
    }, () => { if (active) setUrl(null) })
    return () => { active = false }
  }, [id])
  const alt = images.imageLabel + ' ' + position
  return <div className="thumbnail">
    {url ? <>
      <button aria-label={images.preview + ' ' + position} onClick={() => preview.current?.showModal()}>
        <img src={url} alt={alt} onError={() => setUrl(null)} />
      </button>
      <dialog className="preview" ref={preview} aria-label={alt} onClick={() => preview.current?.close()}>
        <button className="icon" aria-label={actions.close}><Icon name="close" /></button>
        <img src={url} alt={alt} />
      </dialog>
    </> : <span role="status">{url === null ? images.unavailable : '…'}</span>}
    {remove && <button className="remove-image" aria-label={images.removeImage + ' ' + position}
      onClick={remove}><Icon name="close" size={14} /></button>}
  </div>
}

export function Images({ ids, remove }: { ids?: string[]; remove?: (index: number) => void }) {
  if (!ids?.length) return null
  return <div className="images">{ids.map((id, index) =>
    <Thumbnail key={index + '-' + id} id={id} position={index + 1} remove={remove && (() => remove(index))} />
  )}</div>
}
