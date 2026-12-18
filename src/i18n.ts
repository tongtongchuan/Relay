import { createContext, useContext } from 'react'
import connectionErrorsByLocale from './connection-errors.json' with { type: 'json' }
import limits from './image-limits.json' with { type: 'json' }
import messagesByLocale from './messages.json' with { type: 'json' }
import outcomes from './outcomes.json' with { type: 'json' }
import problems from './problems.json' with { type: 'json' }

export type Locale = keyof typeof messagesByLocale
type Copy = typeof messagesByLocale.en

// Every locale must provide the same keys as the English copy.
const copies: Record<Locale, Copy> = messagesByLocale
const translatedProblems: Record<Locale, typeof problems.en> = problems
const translatedOutcomes: Record<Locale, typeof outcomes.en> = outcomes

export const Language = createContext<Locale>('en')

type MessageGroup = { [key: string]: string | MessageGroup }
const placeholders = new Map(Object.entries(limits).map(([key, value]) => [`{${key}}`, String(value)]))

function fill(group: MessageGroup) {
  for (const [key, value] of Object.entries(group)) {
    if (typeof value === 'string') {
      group[key] = value.replace(/\{\w+\}/g, token => placeholders.get(token) ?? token)
    } else {
      fill(value)
    }
  }
}

function translations(locale: Locale) {
  const messages = copies[locale]
  const transport = messages.connection.communicationError
  const copy = structuredClone({
    messages,
    connectionErrors: {
      ...connectionErrorsByLocale[locale],
      desktop: messages.connection.desktopRequiredError,
      transport,
    },
    failures: { ...translatedProblems[locale], transport },
    chatStatus: { ...messages.chat.activity, ...messages.chat.status, ...translatedOutcomes[locale] },
  })
  fill(copy)
  return copy
}

const languages = { en: translations('en'), zh: translations('zh') }

export function useTranslations() {
  return languages[useContext(Language)]
}
