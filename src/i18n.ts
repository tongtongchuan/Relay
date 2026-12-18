import connectionErrorsByLocale from './connection-errors.json'
import messagesByLocale from './messages.json'
import outcomes from './outcomes.json'
import problems from './problems.json'

type Locale = keyof typeof messagesByLocale
type Copy = typeof messagesByLocale.en

// Every locale must provide the same keys as the English copy.
const copies: Record<Locale, Copy> = messagesByLocale

const locale: Locale = navigator.language.startsWith('zh') ? 'zh' : 'en'

export const language = locale === 'zh' ? 'zh-CN' : 'en'

export const messages = copies[locale]

// Keep code-based lookups separate from the labels used directly by views.
export const connectionErrors = {
  ...connectionErrorsByLocale[locale],
  desktop: messages.connection.desktopRequiredError,
  transport: messages.connection.communicationError,
}

const translatedProblems: Record<Locale, typeof problems.en> = problems
export const failures = { ...translatedProblems[locale], transport: messages.connection.communicationError }

const translatedOutcomes: Record<Locale, typeof outcomes.en> = outcomes
export const chatStatus = { ...messages.chat.activity, ...messages.chat.status, ...translatedOutcomes[locale] }
