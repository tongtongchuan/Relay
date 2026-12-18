import connectionErrors from './connection-errors.json'
import messagesByLocale from './messages.json'
import outcomes from './outcomes.json'
import problems from './problems.json'

type Locale = keyof typeof messagesByLocale
type Copy = typeof messagesByLocale.en

// Every locale must provide the same keys as the English copy.
const copies: Record<Locale, Copy> = messagesByLocale

const locale: Locale = navigator.language.startsWith('zh') ? 'zh' : 'en'

export const language = locale === 'zh' ? 'zh-CN' : 'en'

// Connection error reasons are owned by Rust and validated against both translations
// in src-tauri/src/codex/tests.rs.
export const messages = { ...copies[locale], ...connectionErrors[locale] }

const translatedProblems: Record<Locale, typeof problems.en> = problems
export const failures = { ...translatedProblems[locale], transport: messages.transport }

const translatedOutcomes: Record<Locale, typeof outcomes.en> = outcomes
export const chatStatus = { ...messages.progress, ...messages.localProgress, ...translatedOutcomes[locale] }
