import { useLayoutEffect, useRef, type ComponentPropsWithoutRef } from 'react'

type Props = Omit<ComponentPropsWithoutRef<'dialog'>, 'open' | 'onCancel' | 'onClose'> & {
  onDismiss: () => void
}

// Mount only the active dialog. Closing it before removal lets the browser
// restore the opener even when React dismisses the dialog after a save.
export function Dialog({ onDismiss, ...props }: Props) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return <dialog {...props} ref={ref} onCancel={event => {
    event.preventDefault()
    onDismiss()
  }} />
}
