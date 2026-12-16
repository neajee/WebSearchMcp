import { useEffect, useRef, useState, type FormEvent } from 'react'
import { AlertTriangle, Clock3 } from 'lucide-react'
import type { CacheEntry } from '../types'
import { cx, useEscape } from '../lib/dom'

function useScrollLock(active: boolean) {
  useEffect(() => {
    if (!active) return
    const previous = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    return () => {
      document.body.style.overflow = previous
    }
  }, [active])
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : '操作失败，请稍后重试'
}

const backdropClass =
  'fixed inset-0 z-[80] flex animate-fade-in items-center justify-center bg-black/60 p-5 backdrop-blur-md max-md:items-end max-md:p-0'
const cardClass =
  'grid w-[min(450px,100%)] animate-modal-in grid-cols-[auto_minmax(0,1fr)] gap-x-3.5 rounded-2xl border border-white/8 bg-[#17171a] p-[22px] shadow-[0_24px_70px_rgba(0,0,0,0.6)] max-md:w-full max-md:rounded-b-none max-md:rounded-t-2xl max-md:p-[18px]'
const actionsClass = 'col-span-full mt-5 flex justify-end gap-2'
const inlineErrorClass =
  'mt-2.5 rounded-lg bg-danger/10 px-2.5 py-2 text-xs leading-normal text-[#f2a6a6]'

interface ConfirmDialogProps {
  open: boolean
  title: string
  description: string
  confirmLabel: string
  danger?: boolean
  onConfirm: () => Promise<void> | void
  onClose: () => void
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel,
  danger,
  onConfirm,
  onClose,
}: ConfirmDialogProps) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const cancelRef = useRef<HTMLButtonElement>(null)

  useScrollLock(open)
  useEscape(open, () => {
    if (!busy) onClose()
  })

  useEffect(() => {
    if (open) {
      setError('')
      setBusy(false)
      window.setTimeout(() => cancelRef.current?.focus(), 0)
    }
  }, [open, title])

  if (!open) return null

  const handleConfirm = async () => {
    setBusy(true)
    setError('')
    try {
      await onConfirm()
      onClose()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div
      className={backdropClass}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !busy) onClose()
      }}
    >
      <section className={cardClass} role="alertdialog" aria-modal="true" aria-labelledby="confirmTitle">
        <div
          className={cx(
            'row-start-1 grid size-[38px] place-items-center rounded-[11px]',
            danger ? 'bg-danger/12 text-[#f29b9b]' : 'bg-white/6 text-fg-2',
          )}
          aria-hidden="true"
        >
          <AlertTriangle size={18} />
        </div>
        <div className="min-w-0">
          <h2 id="confirmTitle" className="m-0 text-base leading-[1.4] font-semibold tracking-[-0.015em]">
            {title}
          </h2>
          <p className="mt-[7px] mb-0 text-[13px] leading-[1.65] text-fg-2">{description}</p>
          {error ? <div className={inlineErrorClass}>{error}</div> : null}
        </div>
        <div className={actionsClass}>
          <button ref={cancelRef} type="button" className="btn btn-secondary" onClick={onClose} disabled={busy}>
            取消
          </button>
          <button
            type="button"
            className={danger ? 'btn btn-danger' : 'btn btn-primary'}
            onClick={() => void handleConfirm()}
            disabled={busy}
          >
            {busy ? '处理中…' : confirmLabel}
          </button>
        </div>
      </section>
    </div>
  )
}

interface TtlDialogProps {
  entry: CacheEntry | null
  onClose: () => void
  onSubmit: (entry: CacheEntry, hours: number) => Promise<void>
}

function initialHours(entry: CacheEntry | null): string {
  if (!entry) return '168'
  if (entry.pinned) return '720'
  const remaining = new Date(entry.expires_at).getTime() - Date.now()
  if (!Number.isFinite(remaining)) return '168'
  return String(Math.max(1, Math.min(87600, Math.ceil(remaining / 3_600_000))))
}

export function TtlDialog({ entry, onClose, onSubmit }: TtlDialogProps) {
  const [value, setValue] = useState(() => initialHours(entry))
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const inputRef = useRef<HTMLInputElement>(null)
  const open = entry !== null

  useScrollLock(open)
  useEscape(open, () => {
    if (!busy) onClose()
  })

  useEffect(() => {
    if (!entry) return
    setValue(initialHours(entry))
    setError('')
    setBusy(false)
    window.setTimeout(() => {
      inputRef.current?.focus()
      inputRef.current?.select()
    }, 0)
  }, [entry])

  if (!entry) return null

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault()
    const hours = Number(value)
    if (!Number.isFinite(hours) || hours < 1) {
      setError('请输入不小于 1 的小时数')
      return
    }
    if (hours > 87600) {
      setError('有效期不能超过 87,600 小时（10 年）')
      return
    }
    setBusy(true)
    setError('')
    try {
      await onSubmit(entry, hours)
      onClose()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div
      className={backdropClass}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !busy) onClose()
      }}
    >
      <form className={cardClass} role="dialog" aria-modal="true" aria-labelledby="ttlTitle" onSubmit={handleSubmit}>
        <div
          className="row-start-1 grid size-[38px] place-items-center rounded-[11px] bg-white/6 text-fg-2"
          aria-hidden="true"
        >
          <Clock3 size={18} />
        </div>
        <div className="min-w-0">
          <h2 id="ttlTitle" className="m-0 text-base leading-[1.4] font-semibold tracking-[-0.015em]">
            设置缓存有效期
          </h2>
          <p className="mt-2.5 mb-3 line-clamp-2 rounded-lg bg-white/4 px-2.5 py-2 text-[13px] break-words text-fg-2">
            {entry.query}
          </p>
          <label className="flex flex-col gap-1.5">
            <span className="flex items-center justify-between gap-2.5 text-xs font-medium text-fg-2">有效期</span>
            <div className="relative flex items-center">
              <input
                ref={inputRef}
                className="field-control h-10 pr-12 font-mono [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
                type="number"
                min={1}
                max={87600}
                step={1}
                value={value}
                onChange={(event) => setValue(event.target.value)}
                disabled={busy}
                aria-invalid={Boolean(error)}
              />
              <span className="pointer-events-none absolute right-3 text-xs text-fg-3">小时</span>
            </div>
          </label>
          <p className="mt-2 mb-0 text-xs leading-[1.55] text-fg-3">
            保存后将从当前时间重新计算到期时间，并取消固定状态。
          </p>
          {error ? <div className={inlineErrorClass}>{error}</div> : null}
        </div>
        <div className={actionsClass}>
          <button type="button" className="btn btn-secondary" onClick={onClose} disabled={busy}>
            取消
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy}>
            {busy ? '保存中…' : '保存'}
          </button>
        </div>
      </form>
    </div>
  )
}
