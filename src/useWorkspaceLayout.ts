import { useEffect, useLayoutEffect, useRef, useState } from 'react'

function focusComposer() {
  const target = document.querySelector<HTMLElement>('.composer textarea')
    ?? document.querySelector<HTMLElement>('main .welcome button:enabled, main header button:enabled')
  target?.focus({ preventScroll: true })
}

export function useWorkspaceLayout() {
  const [narrow] = useState(() => window.matchMedia('(max-width: 720px)'))
  const [compact, setCompact] = useState(narrow.matches)
  const [expanded, setExpanded] = useState(true)
  const [drawer, setDrawer] = useState(false)
  const [modal, show] = useState<'settings' | 'providers'>()
  const returnTo = useRef<HTMLElement | null>(null)
  const sidebar = compact ? drawer : expanded

  useEffect(() => {
    // A narrow drawer is temporary. Resizing leaves the wide layout's choice intact.
    const resize = () => {
      setCompact(narrow.matches)
      setDrawer(false)
    }
    narrow.addEventListener('change', resize)
    return () => narrow.removeEventListener('change', resize)
  }, [narrow])

  useLayoutEffect(() => {
    if (modal || document.querySelector('dialog[open]')) return
    if (drawer) {
      if (!document.activeElement?.closest('aside')) {
        document.querySelector<HTMLElement>('aside header button')?.focus()
      }
      return
    }
    // React has now removed hidden controls and lifted inert from the main panel.
    const target = returnTo.current
    returnTo.current = null
    if (document.activeElement && document.activeElement !== document.body) return
    if (target?.isConnected) target.focus({ preventScroll: true })
    if (document.activeElement === document.body) focusComposer()
  }, [compact, sidebar, drawer, modal])

  function toggleSidebar() {
    if (!compact) return setExpanded(!expanded)
    if (!drawer && document.activeElement instanceof HTMLElement) returnTo.current = document.activeElement
    setDrawer(!drawer)
  }

  function focusChat() {
    returnTo.current = null
    setDrawer(false)
    requestAnimationFrame(focusComposer)
  }

  return { sidebar, drawer, toggleSidebar, focusChat, modal, show, close: () => show(undefined) }
}
