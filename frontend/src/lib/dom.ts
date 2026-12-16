import { useEffect, useRef } from 'react'

export function cx(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(' ')
}

const DOT_TONES = {
  ok: 'bg-ok',
  muted: 'bg-[#6f6f78]',
  error: 'bg-danger',
  exact: 'bg-accent',
  similar: 'bg-violet-hit',
  miss: 'bg-[#5a5a63]',
} as const

export type DotTone = keyof typeof DOT_TONES

export function dotClass(tone: DotTone = 'muted'): string {
  return cx('inline-block size-[7px] shrink-0 rounded-full', DOT_TONES[tone])
}

export async function copyToClipboard(text: string): Promise<void> {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text)
      return
    } catch {
      // Fall through to execCommand when clipboard permission is unavailable.
    }
  }
  const textarea = document.createElement('textarea')
  textarea.value = text
  textarea.setAttribute('readonly', '')
  textarea.style.position = 'fixed'
  textarea.style.opacity = '0'
  document.body.appendChild(textarea)
  textarea.select()
  const ok = document.execCommand('copy')
  document.body.removeChild(textarea)
  if (!ok) throw new Error('浏览器不支持自动复制')
}

export function useEscape(active: boolean, onEscape: () => void) {
  const callbackRef = useRef(onEscape)
  callbackRef.current = onEscape
  useEffect(() => {
    if (!active) return
    const handler = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation()
        callbackRef.current()
      }
    }
    document.addEventListener('keydown', handler)
    return () => document.removeEventListener('keydown', handler)
  }, [active])
}

export function useInterval(callback: () => void, delay: number | null) {
  const savedCallback = useRef(callback)
  useEffect(() => {
    savedCallback.current = callback
  }, [callback])
  useEffect(() => {
    if (delay === null) return
    const timer = window.setInterval(() => savedCallback.current(), delay)
    return () => window.clearInterval(timer)
  }, [delay])
}
