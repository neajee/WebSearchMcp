import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import {
  Check,
  Clock3,
  Copy,
  Eye,
  MoreHorizontal,
  Pin,
  RefreshCw,
  Trash2,
} from 'lucide-react'
import type { CacheEntry } from '../types'
import { count, entryMeta, entryStatus, formatShortDate, ttlInfo } from '../lib/format'
import { cx, dotClass } from '../lib/dom'

export interface EntryActions {
  onOpenDetail: (key: string) => void
  onRefresh: (entry: CacheEntry) => void
  onTogglePin: (entry: CacheEntry) => void
  onEditTtl: (entry: CacheEntry) => void
  onCopy: (entry: CacheEntry) => void
  onDelete: (entry: CacheEntry) => void
}

interface EntryMenuProps extends EntryActions {
  entry: CacheEntry
}

function EntryMenu({ entry, ...actions }: EntryMenuProps) {
  const [open, setOpen] = useState(false)
  const [openUp, setOpenUp] = useState(false)
  const wrapRef = useRef<HTMLDivElement>(null)
  const buttonRef = useRef<HTMLButtonElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const panel = panelRef.current
    const trigger = buttonRef.current
    if (panel && trigger) {
      const rect = trigger.getBoundingClientRect()
      const height = panel.offsetHeight
      setOpenUp(rect.bottom + height + 14 > window.innerHeight && rect.top - height - 14 > 0)
      panel.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus()
    }

    const handlePointer = (event: MouseEvent) => {
      if (!wrapRef.current?.contains(event.target as Node)) setOpen(false)
    }
    const handleKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        event.stopImmediatePropagation()
        setOpen(false)
        buttonRef.current?.focus()
      }
    }
    const handleResize = () => setOpen(false)
    document.addEventListener('mousedown', handlePointer)
    document.addEventListener('keydown', handleKey)
    window.addEventListener('resize', handleResize)
    return () => {
      document.removeEventListener('mousedown', handlePointer)
      document.removeEventListener('keydown', handleKey)
      window.removeEventListener('resize', handleResize)
    }
  }, [open])

  const run = (action: () => void) => {
    setOpen(false)
    action()
  }

  const handleMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const items = Array.from(
      panelRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? [],
    )
    if (!items.length) return
    const current = items.indexOf(document.activeElement as HTMLButtonElement)
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      const step = event.key === 'ArrowDown' ? 1 : -1
      items[(current + step + items.length) % items.length]?.focus()
    } else if (event.key === 'Home') {
      event.preventDefault()
      items[0]?.focus()
    } else if (event.key === 'End') {
      event.preventDefault()
      items[items.length - 1]?.focus()
    } else if (event.key === 'Tab') {
      setOpen(false)
    }
  }

  const item = (label: string, Icon: typeof Eye, action: () => void, danger = false) => (
    <button
      type="button"
      role="menuitem"
      className={cx(
        'flex h-[34px] w-full cursor-pointer items-center gap-2.5 rounded-lg px-2.5 text-left text-[13px] transition-colors duration-150 focus-visible:outline-none',
        danger
          ? 'text-[#ef9a9a] hover:bg-danger/12 hover:text-[#ffc2c2] focus-visible:bg-danger/12 focus-visible:text-[#ffc2c2] [&_svg]:text-[#ef9a9a]'
          : 'text-fg-2 hover:bg-white/[0.07] hover:text-fg focus-visible:bg-white/[0.07] focus-visible:text-fg [&_svg]:text-fg-3 hover:[&_svg]:text-fg-2',
      )}
      onClick={() => run(action)}
    >
      <Icon size={15} strokeWidth={1.9} aria-hidden="true" />
      <span>{label}</span>
    </button>
  )

  return (
    <div
      className="relative shrink-0"
      ref={wrapRef}
      onClick={(event) => event.stopPropagation()}
    >
      <button
        ref={buttonRef}
        type="button"
        className="icon-btn -my-1 -mr-1.5 size-8 max-md:-mr-1"
        aria-label="更多操作"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        <MoreHorizontal size={18} aria-hidden="true" />
      </button>
      {open ? (
        <div
          ref={panelRef}
          className={cx(
            'absolute right-0 z-30 min-w-[190px] animate-menu-in rounded-xl border border-white/9 bg-[#1b1b1f] p-1.5 shadow-[0_18px_44px_rgba(0,0,0,0.58),0_2px_8px_rgba(0,0,0,0.3)]',
            openUp ? 'top-auto bottom-[calc(100%+6px)] origin-bottom-right' : 'top-[calc(100%+6px)] origin-top-right',
          )}
          role="menu"
          aria-label={`${entry.query} 的操作`}
          onKeyDown={handleMenuKeyDown}
        >
          {item('查看详情', Eye, () => actions.onOpenDetail(entry.cache_key))}
          {item('刷新缓存', RefreshCw, () => actions.onRefresh(entry))}
          {item(entry.pinned ? '取消固定' : '固定缓存', Pin, () => actions.onTogglePin(entry))}
          {item('设置有效期', Clock3, () => actions.onEditTtl(entry))}
          {item('复制查询词', Copy, () => actions.onCopy(entry))}
          <div className="mx-1 my-1.5 h-px bg-line" role="separator" />
          {item('删除记录', Trash2, () => actions.onDelete(entry), true)}
        </div>
      ) : null}
    </div>
  )
}

interface HighlightedTextProps {
  text: string
  term?: string
}

function HighlightedText({ text, term }: HighlightedTextProps) {
  const needle = (term ?? '').trim()
  if (!needle) return <>{text}</>
  const lowerText = text.toLocaleLowerCase()
  const lowerNeedle = needle.toLocaleLowerCase()
  const parts: ReactNode[] = []
  let cursor = 0
  while (cursor < text.length) {
    const index = lowerText.indexOf(lowerNeedle, cursor)
    if (index < 0) {
      parts.push(text.slice(cursor))
      break
    }
    if (index > cursor) parts.push(text.slice(cursor, index))
    parts.push(
      <mark key={`${index}-${cursor}`} className="-mx-px rounded-[3px] bg-accent/22 px-0.5 text-[#ffe2d1]">
        {text.slice(index, index + needle.length)}
      </mark>,
    )
    cursor = index + needle.length
  }
  return <>{parts.length ? parts : text}</>
}

interface EntryRowProps extends EntryActions {
  entry: CacheEntry
  selectable?: boolean
  selected?: boolean
  onSelect?: (key: string, checked: boolean) => void
  highlight?: string
}

const ttlFillTone: Record<string, string> = {
  normal: 'bg-[#c9c9d0]',
  pinned: 'bg-ok',
  low: 'bg-danger',
  expired: 'bg-transparent',
}

export function EntryRow({
  entry,
  selectable,
  selected,
  onSelect,
  highlight,
  ...actions
}: EntryRowProps) {
  const status = entryStatus(entry)
  const ttl = ttlInfo(entry)
  const openDetail = () => actions.onOpenDetail(entry.cache_key)

  return (
    <article
      className={cx(
        'entry relative -mx-2 flex cursor-pointer items-start gap-3 rounded-lg px-2 py-4 outline-none transition-colors duration-150 max-md:gap-[9px] max-md:py-3.5',
        'focus-visible:bg-white/[0.045] focus-within:z-10',
        selected ? 'bg-accent/[0.065] hover:bg-accent/[0.085]' : 'hover:bg-white/[0.032]',
      )}
      tabIndex={0}
      aria-label={`查看缓存详情：${entry.query}`}
      onClick={openDetail}
      onKeyDown={(event) => {
        if (event.target !== event.currentTarget) return
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault()
          openDetail()
        }
      }}
    >
      {selectable ? (
        <label
          className="relative mt-px inline-flex shrink-0 cursor-pointer items-center justify-center"
          onClick={(event) => event.stopPropagation()}
        >
          <input
            type="checkbox"
            className="check-input peer absolute inset-0 size-full cursor-pointer opacity-0"
            checked={Boolean(selected)}
            onChange={(event) => onSelect?.(entry.cache_key, event.target.checked)}
            aria-label={`选择 ${entry.query}`}
          />
          <span className="checkbox-box" aria-hidden="true">
            <Check size={12} strokeWidth={3} />
          </span>
        </label>
      ) : null}

      <div className="min-w-0 flex-1">
        <div className="flex items-start gap-2">
          <h3 className="m-0 min-w-0 flex-1 pr-1 text-[15px] leading-[1.55] font-semibold tracking-[-0.012em] break-words text-fg max-md:text-[14.5px]">
            <HighlightedText text={entry.query} term={highlight} />
          </h3>
          <EntryMenu entry={entry} {...actions} />
        </div>

        <div className="mt-[5px] flex flex-wrap items-center gap-x-[7px] gap-y-1 text-xs leading-[1.55] text-fg-3 max-md:gap-x-1.5 max-md:gap-y-1">
          <span className="inline-flex items-center gap-1.5 font-medium whitespace-nowrap text-fg-2">
            <i className={dotClass(status.tone)} aria-hidden="true" />
            {status.label}
          </span>
          <span className="text-fg-4" aria-hidden="true">·</span>
          <span className="whitespace-nowrap text-fg-2">{count(entry.result_count)} 条结果</span>
          <span className="text-fg-4" aria-hidden="true">·</span>
          <span className="min-w-0 break-words text-fg-3">{entryMeta(entry)}</span>
        </div>

        <div className="mt-[11px] flex flex-wrap items-center justify-between gap-x-[18px] gap-y-2 max-md:mt-2.5 max-md:gap-x-3">
          <div className="flex min-w-0 items-center gap-2.5" title={ttl.title}>
            <span
              className="block h-1 w-24 shrink-0 overflow-hidden rounded-full bg-white/9 max-md:w-19"
              aria-hidden="true"
            >
              <i
                className={cx('block h-full rounded-full transition-[width] duration-300 ease-smooth', ttlFillTone[ttl.tone])}
                style={{ width: `${ttl.percent}%` }}
              />
            </span>
            <span className="text-xs leading-normal whitespace-nowrap text-fg-3">{ttl.text}</span>
          </div>
          <div className="ml-auto flex flex-wrap items-center gap-x-[7px] gap-y-1 text-xs leading-normal whitespace-nowrap text-fg-3 max-md:ml-0">
            <span>
              精确 <b className="font-mono text-[11.5px] font-medium text-fg-2">{count(entry.exact_hits)}</b>
            </span>
            <span className="text-fg-4" aria-hidden="true">·</span>
            <span>
              相似 <b className="font-mono text-[11.5px] font-medium text-fg-2">{count(entry.similar_hits)}</b>
            </span>
            <span className="text-fg-4 max-md:hidden" aria-hidden="true">·</span>
            <span className="max-md:hidden" title={`缓存于 ${entry.cached_at}`}>
              缓存于 {formatShortDate(entry.cached_at)}
            </span>
          </div>
        </div>
      </div>
    </article>
  )
}
