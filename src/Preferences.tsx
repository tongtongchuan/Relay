import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Icon } from './Icon'
import { useTranslations, type Locale } from './i18n'

const key = 'relay.preferences'
const themes = ['system', 'light', 'dark'] as const
type Preferences = { theme: typeof themes[number]; language: Locale | 'system' }

function readPreferences(): Preferences {
  const defaults: Preferences = { language: 'system', theme: 'system' }
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? 'null')
    return {
      language: value?.language === 'zh' || value?.language === 'en' ? value.language : 'system',
      theme: themes.includes(value?.theme) ? value.theme : 'system',
    }
  } catch {
    return defaults
  }
}

function systemLanguage(): Locale {
  return navigator.language.startsWith('zh') ? 'zh' : 'en'
}

export function usePreferences() {
  const [preferences, set] = useState(readPreferences)
  const [failed, setFailed] = useState(false)
  const [system, setSystem] = useState(systemLanguage)
  const locale = preferences.language === 'system' ? system : preferences.language
  useEffect(() => {
    const changed = () => setSystem(systemLanguage())
    window.addEventListener('languagechange', changed)
    return () => window.removeEventListener('languagechange', changed)
  }, [])
  useLayoutEffect(() => {
    document.documentElement.lang = locale === 'zh' ? 'zh-CN' : 'en'
    const dark = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = () => {
      document.documentElement.dataset.theme = preferences.theme === 'system'
        ? dark.matches ? 'dark' : 'light' : preferences.theme
    }
    apply()
    dark.addEventListener('change', apply)
    return () => dark.removeEventListener('change', apply)
  }, [locale, preferences.theme])

  function change(update: Partial<Preferences>) {
    const next = { ...preferences, ...update }
    set(next)
    try {
      localStorage.setItem(key, JSON.stringify(next))
      setFailed(false)
    } catch {
      setFailed(true)
    }
  }

  return { preferences, locale, change, failed }
}

export const mac = /Mac/i.test(navigator.platform)

type Props = { options: ReturnType<typeof usePreferences>; close: () => void }

export function PreferencesDialog({ options: { preferences, change, failed }, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const { messages: { preferences: text, actions, navigation, chat, composer } } = useTranslations()
  useEffect(() => { dialog.current?.showModal() }, [])
  const primary = mac ? '⌘' : 'Ctrl'
  return <dialog className="preferences" aria-labelledby="settings-title" ref={dialog} onCancel={close}>
    <header>
      <h2 id="settings-title">{text.title}</h2>
      <button className="icon" aria-label={actions.close} onClick={close}><Icon name="close" /></button>
    </header>
    <label>{text.languageLabel}
      <select value={preferences.language} onChange={e => change({ language: e.target.value as Preferences['language'] })}>
        <option value="system">{text.system}</option>
        <option value="en" lang="en">English</option>
        <option value="zh" lang="zh-CN">简体中文</option>
      </select>
    </label>
    <label>{text.themeLabel}
      <select value={preferences.theme} onChange={e => change({ theme: e.target.value as Preferences['theme'] })}>
        {themes.map(theme => <option key={theme} value={theme}>{text[theme]}</option>)}
      </select>
    </label>
    {failed && <p role="alert" className="error">{text.saveError}</p>}
    <h3>{text.shortcutsHeading}</h3>
    <dl>{[
      [chat.newChat, primary + '+N'], [navigation.chooseFolder, primary + '+O'],
      [navigation.toggleSidebar, primary + '+Shift+S'], [text.title, primary + '+,'],
      [text.focusComposer, primary + '+L'], [text.newLine, 'Shift+Enter'], [composer.stopReply, 'Esc'],
    ].map(([label, shortcut]) => <div key={label}><dt>{label}</dt><dd><kbd>{shortcut}</kbd></dd></div>)}</dl>
  </dialog>
}
