import type { CacheEntry } from '../types'

const pad = (value: number) => String(value).padStart(2, '0')

export const count = (value: number | null | undefined) => (value ?? 0).toLocaleString('zh-CN')

type DateInput = string | number | Date | null | undefined

function toDate(value?: DateInput): Date | null {
  if (value === null || value === undefined || value === '') return null
  const date = value instanceof Date ? value : new Date(value)
  return Number.isNaN(date.getTime()) ? null : date
}

export function formatDateTime(value?: DateInput): string {
  const date = toDate(value)
  if (!date) return '—'
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

export function formatDateTimeSeconds(value?: DateInput): string {
  const date = toDate(value)
  if (!date) return '—'
  return `${formatDateTime(date)}:${pad(date.getSeconds())}`
}

export function formatShortDate(value?: DateInput): string {
  const date = toDate(value)
  if (!date) return '—'
  return `${pad(date.getMonth() + 1)}/${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

export function formatClock(value: Date): string {
  return `${pad(value.getHours())}:${pad(value.getMinutes())}:${pad(value.getSeconds())}`
}

export function formatBytes(bytes: number | null | undefined): string {
  const value = bytes ?? 0
  if (value >= 1024 * 1024 * 1024) return `${(value / (1024 * 1024 * 1024)).toFixed(2)} GB`
  if (value >= 1024 * 1024) return `${(value / (1024 * 1024)).toFixed(2)} MB`
  if (value >= 1024) return `${(value / 1024).toFixed(1)} KB`
  return `${value} B`
}

export function formatMs(value: number | null | undefined): string {
  const ms = Math.max(0, value ?? 0)
  if (ms >= 1000) return `${(ms / 1000).toFixed(2)} s`
  return `${Math.round(ms)} ms`
}

export function formatDurationMs(value: number | null | undefined): string {
  const ms = Math.max(0, value ?? 0)
  if (ms >= 3_600_000) return `${(ms / 3_600_000).toFixed(1)} 小时`
  if (ms >= 60_000) return `${(ms / 60_000).toFixed(1)} 分钟`
  if (ms >= 1000) return `${(ms / 1000).toFixed(1)} 秒`
  return `${Math.round(ms)} ms`
}

export function timeRangeLabel(value?: string | null): string {
  if (!value) return ''
  const labels: Record<string, string> = {
    day: '1 天',
    week: '1 周',
    month: '1 月',
    year: '1 年',
  }
  return labels[value] ?? value
}

export function entryMeta(entry: CacheEntry): string {
  return [
    entry.category || 'general',
    entry.language || '默认语言',
    timeRangeLabel(entry.time_range),
    `第 ${entry.page || 1} 页`,
  ]
    .filter(Boolean)
    .join(' · ')
}

export function entryStatus(entry: Pick<CacheEntry, 'expired' | 'pinned'>): {
  label: string
  tone: 'ok' | 'muted'
} {
  if (entry.expired) return { label: '已过期', tone: 'muted' }
  if (entry.pinned) return { label: '已固定', tone: 'ok' }
  return { label: '有效', tone: 'ok' }
}

export interface TtlInfo {
  percent: number
  text: string
  tone: 'normal' | 'pinned' | 'low' | 'expired'
  title: string
}

export function ttlInfo(entry: Pick<CacheEntry, 'expired' | 'pinned' | 'cached_at' | 'expires_at'>): TtlInfo {
  if (entry.pinned) {
    return { percent: 100, text: '固定 · 不过期', tone: 'pinned', title: '已固定，不会自动过期' }
  }
  const now = Date.now()
  const expires = new Date(entry.expires_at).getTime()
  const cached = new Date(entry.cached_at).getTime()
  if (entry.expired || !Number.isFinite(expires) || expires <= now) {
    return {
      percent: 0,
      text: '已过期',
      tone: 'expired',
      title: entry.expires_at ? `到期时间 ${formatDateTime(entry.expires_at)}` : '已过期',
    }
  }
  const remaining = expires - now
  const total = Number.isFinite(cached) && expires > cached ? expires - cached : 0
  const ratio = total > 0 ? (remaining / total) * 100 : 100
  const percent = Math.max(3, Math.min(100, ratio))
  return {
    percent,
    text: `剩余 ${formatRemaining(remaining)}`,
    tone: ratio < 12 ? 'low' : 'normal',
    title: `到期时间 ${formatDateTime(entry.expires_at)}`,
  }
}

function formatRemaining(ms: number): string {
  const day = 86_400_000
  const hour = 3_600_000
  const minute = 60_000
  if (ms >= day) {
    const days = Math.floor(ms / day)
    return `${days} 天`
  }
  if (ms >= hour) return `${Math.max(1, Math.ceil(ms / hour))} 小时`
  return `${Math.max(1, Math.ceil(ms / minute))} 分钟`
}

export function safeUrl(value?: string | null): string {
  if (!value) return ''
  try {
    const url = new URL(value)
    return ['http:', 'https:'].includes(url.protocol) ? url.href : ''
  } catch {
    return ''
  }
}

export function shortUrl(value: string): string {
  try {
    const url = new URL(value)
    const path = url.pathname === '/' ? '' : url.pathname
    return `${url.hostname}${path}`
  } catch {
    return value
  }
}

export function formatRate(value: number | null | undefined): string {
  const numeric = Number.isFinite(value ?? NaN) ? (value as number) : 0
  const clamped = Math.min(100, Math.max(0, numeric))
  return `${clamped.toFixed(1)}%`
}
