import type { ReactNode } from 'react'
import { cx } from '../lib/dom'

interface EmptyStateProps {
  icon: ReactNode
  title: string
  description: string
  action?: ReactNode
  compact?: boolean
}

export function EmptyState({ icon, title, description, action, compact }: EmptyStateProps) {
  return (
    <div
      className={cx(
        'flex flex-col items-center justify-center gap-1.5 px-6 text-center',
        compact ? 'min-h-0 px-3 py-5' : 'min-h-[220px] py-11',
      )}
    >
      <span
        className={cx(
          'mb-1.5 grid place-items-center rounded-xl bg-white/[0.055] text-fg-3',
          compact ? 'size-9 rounded-[10px]' : 'size-[42px]',
        )}
        aria-hidden="true"
      >
        {icon}
      </span>
      <strong className="text-sm leading-normal font-medium text-fg-2">{title}</strong>
      <p className="m-0 max-w-[340px] text-[13px] leading-[1.6] text-fg-3">{description}</p>
      {action ? <div className="mt-3">{action}</div> : null}
    </div>
  )
}

interface ErrorStateProps {
  message: string
  onRetry?: () => void
}

export function ErrorState({ message, onRetry }: ErrorStateProps) {
  return (
    <div
      className="m-3.5 flex items-center justify-between gap-4 rounded-xl bg-danger/[0.07] p-[18px]"
      role="alert"
    >
      <div>
        <strong className="block text-[13.5px] font-medium text-[#f3b0b0]">读取失败</strong>
        <p className="mt-0.5 mb-0 text-xs leading-[1.55] text-fg-2">{message}</p>
      </div>
      {onRetry ? (
        <button type="button" className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs" onClick={onRetry}>
          重试
        </button>
      ) : null}
    </div>
  )
}

interface SkeletonRowsProps {
  rows?: number
  variant?: 'entry' | 'table'
}

export function SkeletonRows({ rows = 4, variant = 'entry' }: SkeletonRowsProps) {
  return (
    <div className="flex flex-col" aria-hidden="true">
      {Array.from({ length: rows }, (_, index) => (
        <div
          className={cx(
            'border-t border-line first:border-t-0',
            variant === 'table'
              ? 'flex flex-row items-center gap-6 px-[18px] py-4'
              : 'flex flex-col gap-2.5 px-0.5 py-[18px]',
          )}
          key={index}
        >
          <span className={cx('skeleton h-2.5', variant === 'table' ? 'w-[28%]' : 'w-[40%]')} />
          <span className={cx('skeleton h-2.5', variant === 'table' ? 'flex-1' : 'w-[70%]')} />
          <span className={cx('skeleton h-2.5', variant === 'table' ? 'w-[14%]' : 'w-[55%]')} />
        </div>
      ))}
    </div>
  )
}
