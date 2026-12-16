import { AlertCircle, CheckCircle2, Info } from 'lucide-react'

export type ToastTone = 'success' | 'error' | 'info'

export interface ToastItem {
  id: number
  message: string
  tone: ToastTone
}

interface ToastsProps {
  items: ToastItem[]
}

export function Toasts({ items }: ToastsProps) {
  if (!items.length) return null
  return (
    <div
      className="pointer-events-none fixed right-6 bottom-6 z-[100] flex flex-col items-end gap-2 max-md:inset-x-4 max-md:bottom-4 max-md:items-center"
      role="status"
      aria-live="polite"
    >
      {items.map((item) => (
        <div
          key={item.id}
          className="pointer-events-auto inline-flex max-w-[min(380px,calc(100vw-32px))] animate-toast-in items-center gap-2.5 rounded-[11px] border border-white/10 bg-[#1d1d21] px-3.5 py-2.5 text-[13px] leading-normal text-fg shadow-[0_14px_40px_rgba(0,0,0,0.5)]"
        >
          {item.tone === 'success' ? (
            <CheckCircle2 size={16} className="shrink-0 text-ok" aria-hidden="true" />
          ) : item.tone === 'error' ? (
            <AlertCircle size={16} className="shrink-0 text-danger" aria-hidden="true" />
          ) : (
            <Info size={16} className="shrink-0 text-fg-2" aria-hidden="true" />
          )}
          <span>{item.message}</span>
        </div>
      ))}
    </div>
  )
}
