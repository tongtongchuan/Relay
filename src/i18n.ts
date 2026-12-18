import { createContext, useContext } from 'react'
import connectionErrorsByLocale from './connection-errors.json'
import messagesByLocale from './messages.json'
import outcomes from './outcomes.json'
import problems from './problems.json'

export type Locale = keyof typeof messagesByLocale
type Copy = typeof messagesByLocale.en

// Every locale must provide the same keys as the English copy.
const copies: Record<Locale, Copy> = messagesByLocale
const translatedProblems: Record<Locale, typeof problems.en> = problems
const translatedOutcomes: Record<Locale, typeof outcomes.en> = outcomes

export const Language = createContext<Locale>('en')

function translations(locale: Locale) {
  const messages = copies[locale]
  const transport = messages.connection.communicationError
  return {
    messages,
    connectionErrors: {
      ...connectionErrorsByLocale[locale],
      desktop: messages.connection.desktopRequiredError,
      transport,
    },
    failures: { ...translatedProblems[locale], transport },
    chatStatus: { ...messages.chat.activity, ...messages.chat.status, ...translatedOutcomes[locale] },
  }
}

const languages = { en: translations('en'), zh: translations('zh') }

export function useTranslations() {
  return languages[useContext(Language)]
}
