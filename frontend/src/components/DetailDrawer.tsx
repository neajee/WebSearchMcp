import { useEffect, useRef, useState } from 'react'
import { Check, Copy, Database, ExternalLink, History, X } from 'lucide-react'
import { cacheApi } from '../api'
import type { CacheDetail } from '../types'
import {
  count,
  formatDateTime,
  formatDateTimeSeconds,
  safeUrl,
  timeRangeLabel,
  ttlInfo,
} from '../lib/format'
import { copyToClipboard, cx, dotClass, useEscape } from '../lib/dom'
import { EmptyState, ErrorState } from './EmptyState'

interface DetailDrawerProps {
  cacheKey: string | null
  onClose: () => void
}

export function DetailDrawer({ cacheKey, onClose }: DetailDrawerProps) {
  const [detail, setDetail] = useState<CacheDetail | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [reloadTick, setReloadTick] = useState(0)
  const [copied, setCopied] = useState(false)
  const closeRef = useRef<HTMLButtonElement>(null)
  const open = cacheKey !== null

  useEscape(open, onClose)

  useEffect(() => {
    if (!open) return
    const previous = document.body.style.overflow
    document.body.style.overflow = 'hidden'
    const timer = window.setTimeout(() => closeRef.current?.focus(), 30)
    return () => {
      document.body.style.overflow = previous
      window.clearTimeout(timer)
    }
  }, [open])

  useEffect(() => {
    if (!cacheKey) {
      setDetail(null)
      setError('')
      setCopied(false)
      return
    }
    let cancelled = false
    setLoading(true)
    setError('')
    setCopied(false)
    cacheApi
      .detail(cacheKey)
      .then((data) => {
        if (!cancelled) setDetail(data)
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setDetail(null)
          setError(err instanceof Error ? err.message : '读取缓存详情失败')
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false)
      })
    return () => {
      cancelled = true
    }
  }, [cacheKey, reloadTick])

  if (!open) return null

  const handleCopyKey = async () => {
    if (!detail) return
    try {
      await copyToClipboard(detail.cache_key)
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1600)
    } catch {
      setCopied(false)
    }
  }

  const ttl = detail ? ttlInfo(detail) : null

  const info: Array<[string, string]> = detail
    ? [
        ['状态', detail.pinned ? '已固定' : detail.expired ? '已过期' : '有效'],
        ['分类', (detail.filters.categories ?? (detail.filters.category ? [detail.filters.category] : [])).join(', ') || 'general'],
        ['引擎', (detail.filters.engines ?? []).join(', ') || '默认'],
        ['语言', detail.filters.language || '默认'],
        ['时间范围', timeRangeLabel(detail.filters.time_range) || '不限'],
        ['安全搜索', String(detail.filters.safesearch ?? 0)],
        ['页码', `第 ${detail.filters.pageno ?? 1} 页`],
        ['缓存时间', formatDateTime(detail.cached_at)],
        ['到期时间', detail.pinned ? '永久有效' : formatDateTime(detail.expires_at)],
        ['剩余有效期', ttl?.text.replace(/^剩余\s*/, '') ?? '—'],
        ['命中总数', `${count(detail.exact_hits + detail.similar_hits)} 次`],
        ['命中构成', `精确 ${count(detail.exact_hits)} · 相似 ${count(detail.similar_hits)}`],
      ]
    : []

  return (
    <div
      className="fixed inset-0 z-[60] flex animate-fade-in justify-end bg-black/60 backdrop-blur-md"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose()
      }}
    >
      <aside
        className="flex h-dvh w-[min(680px,94vw)] animate-drawer-in flex-col bg-surface shadow-[-24px_0_80px_rgba(0,0,0,0.55),inset_1px_0_0_rgba(255,255,255,0.06)] max-sm:w-screen max-sm:max-w-none"
        role="dialog"
        aria-modal="true"
        aria-labelledby="detailTitle"
      >
        <header className="flex shrink-0 items-start justify-between gap-4 px-6 pt-6 pb-[18px] max-md:px-4 max-md:pt-[18px] max-md:pb-3.5">
          <div className="min-w-0">
            <span className="eyebrow">CACHE ENTRY</span>
            <h2
              id="detailTitle"
              className="mt-[7px] mb-0 text-xl leading-[1.4] font-semibold tracking-[-0.025em] break-words text-fg"
            >
              {detail?.query || '缓存详情'}
            </h2>
          </div>
          <button ref={closeRef} type="button" className="icon-btn" onClick={onClose} aria-label="关闭详情">
            <X size={18} aria-hidden="true" />
          </button>
        </header>

        <div className="flex-1 overflow-y-auto overscroll-contain px-6 pb-8 max-md:px-4 max-md:pb-7">
          {loading && !detail ? (
            <div className="flex flex-col gap-3.5" aria-hidden="true">
              <div className="mb-2 grid grid-cols-2 gap-2">
                {Array.from({ length: 8 }, (_, index) => (
                  <span className="skeleton h-16 rounded-[10px]" key={index} />
                ))}
              </div>
              <span className="skeleton h-2.5 w-[40%]" />
              <span className="skeleton h-2.5 w-[70%]" />
              <span className="skeleton h-2.5 w-[55%]" />
            </div>
          ) : null}

          {!loading && error ? (
            <ErrorState message={error} onRetry={() => setReloadTick((value) => value + 1)} />
          ) : null}

          {detail && !error ? (
            <>
              <div className="flex flex-wrap items-center gap-2 pb-[18px] text-xs leading-normal text-fg-3">
                <span
                  className={cx(
                    'inline-flex h-[25px] items-center gap-1.5 rounded-[7px] px-2.5 text-xs leading-none font-medium',
                    detail.expired ? 'bg-white/[0.055] text-fg-3' : 'bg-ok/9 text-[#a7dcc0]',
                  )}
                >
                  <i className={dotClass(detail.expired ? 'muted' : 'ok')} aria-hidden="true" />
                  {detail.pinned ? '已固定' : detail.expired ? '已过期' : '有效'}
                </span>
                <span>{count(detail.results?.length ?? 0)} 条结果</span>
                <span className="text-fg-4" aria-hidden="true">·</span>
                <span>{count(detail.exact_hits + detail.similar_hits)} 次命中</span>
                {detail.last_hit_at ? (
                  <>
                    <span className="text-fg-4" aria-hidden="true">·</span>
                    <span>最近命中 {formatDateTime(detail.last_hit_at)}</span>
                  </>
                ) : null}
              </div>

              <div className="grid grid-cols-3 gap-x-4 max-[520px]:grid-cols-2 max-[380px]:grid-cols-1">
                {info.map(([label, value]) => (
                  <div className="flex min-w-0 flex-col gap-0.5 border-b border-line py-2" key={label}>
                    <span className="text-[11px] leading-[1.35] text-fg-3">{label}</span>
                    <strong className="text-[12.5px] leading-[1.45] font-medium break-words text-fg">{value}</strong>
                  </div>
                ))}
                <div className="col-span-full flex min-w-0 flex-col gap-0.5 border-b border-line py-2">
                  <span className="text-[11px] leading-[1.35] text-fg-3">数据库键</span>
                  <div className="flex items-center justify-between gap-2.5">
                    <strong className="font-mono text-[11.5px] font-normal break-all text-fg-2">{detail.cache_key}</strong>
                    <button
                      type="button"
                      className="btn btn-ghost h-6.5 shrink-0 gap-1 rounded-md px-2 text-xs"
                      onClick={() => void handleCopyKey()}
                    >
                      {copied ? <Check size={13} aria-hidden="true" /> : <Copy size={13} aria-hidden="true" />}
                      {copied ? '已复制' : '复制'}
                    </button>
                  </div>
                </div>
              </div>

              <section className="mt-6">
                <div className="mb-2.5 flex items-center justify-between gap-2.5">
                  <h3 className="m-0 flex items-center gap-2 text-[13.5px] leading-normal font-semibold">
                    <History size={15} className="text-fg-3" aria-hidden="true" />
                    命中历史
                  </h3>
                  <span className="font-mono text-xs text-fg-3">{count(detail.hit_history?.length ?? 0)} 条</span>
                </div>
                {detail.hit_history?.length ? (
                  <div className="flex flex-col">
                    {detail.hit_history.map((event, index) => (
                      <div
                        className="grid grid-cols-[110px_minmax(0,1fr)_auto] items-center gap-3 border-b border-line/70 py-2.5 text-xs last:border-b-0 max-md:grid-cols-[minmax(0,1fr)_auto] max-md:gap-x-2.5 max-md:gap-y-0.5"
                        key={`${event.at}-${index}`}
                      >
                        <span className="inline-flex items-center gap-1.5 whitespace-nowrap text-fg-2 max-md:col-start-1 max-md:row-start-1">
                          <i
                            className={dotClass(
                              event.type === 'exact' ? 'exact' : event.type === 'similar' ? 'similar' : 'muted',
                            )}
                            aria-hidden="true"
                          />
                          {event.type === 'exact' ? '精确命中' : event.type === 'similar' ? '相似命中' : '过期兜底'}
                        </span>
                        <span className="font-mono text-[11.5px] whitespace-nowrap text-fg-3 max-md:col-span-full max-md:row-start-2">
                          {formatDateTimeSeconds(event.at)}
                        </span>
                        <strong className="font-mono text-[11.5px] font-medium whitespace-nowrap text-fg-2 max-md:col-start-2 max-md:row-start-1">
                          {event.type === 'stale'
                            ? '上游失败复用'
                            : event.similarity_score == null
                              ? '精确匹配'
                              : `相似度 ${(event.similarity_score * 100).toFixed(1)}%`}
                        </strong>
                      </div>
                    ))}
                  </div>
                ) : (
                  <p className="m-0 border-y border-line py-3 text-xs leading-[1.6] text-fg-3">
                    暂无命中历史。缓存被再次复用时，会在这里记录。
                  </p>
                )}
              </section>

              <section className="mt-6">
                <div className="mb-2.5 flex items-center justify-between gap-2.5">
                  <h3 className="m-0 flex items-center gap-2 text-[13.5px] leading-normal font-semibold">
                    <Database size={15} className="text-fg-3" aria-hidden="true" />
                    缓存结果
                  </h3>
                  <span className="font-mono text-xs text-fg-3">{count(detail.results?.length ?? 0)} 条</span>
                </div>
                {detail.results?.length ? (
                  <div className="flex flex-col gap-0.5">
                    {detail.results.map((result, index) => {
                      const url = safeUrl(result.url)
                      return (
                        <article
                          className="flex gap-3 rounded-[10px] px-2.5 py-[13px] transition-colors hover:bg-white/3"
                          key={`${result.url}-${index}`}
                        >
                          <span className="mt-px grid size-[22px] shrink-0 place-items-center rounded-md bg-white/[0.055] font-mono text-[11px] text-fg-3">
                            {index + 1}
                          </span>
                          <div className="min-w-0 flex-1">
                            {url ? (
                              <a
                                href={url}
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-start gap-1.5 text-sm leading-normal font-medium break-words text-fg no-underline hover:underline hover:underline-offset-[3px] hover:decoration-white/35"
                              >
                                {result.title || url}
                                <ExternalLink size={13} className="mt-1 shrink-0 text-fg-3" aria-hidden="true" />
                              </a>
                            ) : (
                              <strong className="inline-flex items-start gap-1.5 text-sm leading-normal font-medium break-words text-fg">
                                {result.title || '（无标题）'}
                              </strong>
                            )}
                            {url ? <div className="mt-[3px] text-xs leading-normal break-words text-fg-3">{url}</div> : null}
                            {result.snippet ? (
                              <p className="mt-1.5 text-[13px] leading-[1.65] break-words whitespace-pre-wrap text-fg-2">
                                {result.snippet}
                              </p>
                            ) : null}
                          </div>
                        </article>
                      )
                    })}
                  </div>
                ) : (
                  <EmptyState
                    compact
                    icon={<Database size={18} />}
                    title="暂无缓存结果"
                    description="这条记录中没有可展示的搜索结果。"
                  />
                )}
              </section>
            </>
          ) : null}
        </div>
      </aside>
    </div>
  )
}
