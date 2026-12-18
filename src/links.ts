// Validate and show the normalized destination, independent of the link label.
export function webAddress(value: string) {
  try {
    if (!/^https?:\/\//i.test(value) || /[\s\\]/.test(value)) return ''
    const url = new URL(value)
    if (url.username || url.password || !url.hostname) return ''
    return url.href
  } catch {
    return ''
  }
}
