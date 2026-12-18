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

function imageHint(template: string) {
  return template.replaceAll('{maxImages}', String(limits.maxImages))
    .replaceAll('{maxMiB}', String(limits.maxMiB))
    .replaceAll('{maxSide}', String(limits.maxSide))
}

function translations(locale: Locale) {
  const copy = copies[locale]
  const messages = { ...copy, images: { ...copy.images, limitsHint: imageHint(copy.images.limitsHint) } }
  const errors = translatedProblems[locale]
  const transport = messages.connection.communicationError
  return {
    messages,
    connectionErrors: {
      ...connectionErrorsByLocale[locale],
      desktop: messages.connection.desktopRequiredError,
      transport,
    },
    failures: { ...errors, transport, imageLimit: imageHint(errors.imageLimit), invalidImage: imageHint(errors.invalidImage) },
    chatStatus: { ...messages.chat.activity, ...messages.chat.status, ...translatedOutcomes[locale] },
  }
}

const languages = { en: translations('en'), zh: translations('zh') }

export function useTranslations() {
  return languages[useContext(Language)]
}
