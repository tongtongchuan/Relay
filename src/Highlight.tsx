import { common, createLowlight } from 'lowlight'
import type { ReactNode } from 'react'

const syntax = createLowlight(common)
type Token = ReturnType<typeof syntax.highlight>['children'][number]

// Render only text and syntax classes, even when code contains markup.
function render(token: Token, index: number): ReactNode {
  if (token.type === 'text') return token.value
  if (token.type !== 'element') return null
  const classes = token.properties.className
  return <span className={Array.isArray(classes) ? classes.join(' ') : undefined} key={index}>
    {token.children.map(render)}
  </span>
}

export default function Highlight({ code, language }: { code: string; language: string }) {
  if (code.length > 50000 || !syntax.registered(language)) return code
  try {
    return syntax.highlight(language, code).children.map(render)
  } catch {
    return code
  }
}
