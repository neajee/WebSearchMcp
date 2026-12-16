import { useEffect, useState } from 'react'
import { FileText, RefreshCw, RotateCcw, Search, SearchX } from 'lucide-react'
import { cacheApi } from '../api'
import { PageHeader } from '../components/PageHeader'
import { EmptyState, ErrorState, SkeletonRows } from '../components/EmptyState'
import { EngineHealthPanel } from '../components/HealthPanels'
import type { CacheHealthResponse, LogsResponse } from '../types'
import { cx, dotClass, type DotTone } from '../lib/dom'
import { count, formatDateTimeSeconds } from '../lib/format'

interface AppliedFilters {
  q: string
  level: string
}

const LEVEL_STYLE: Record<string, { tone: DotTone; text: string }> = {
  ok: { tone: 'ok', text: 'text-[#a6d9be]' },
  warn: { tone: 'muted', text: 'text-fg-2' },
  error: { tone: 'error', text: 'text-[#f2a4a4]' },
  muted: { tone: 'muted', text: 'text-fg-3' },
}

function levelTone(level: string): keyof typeof LEVEL_STYLE {
  const normalized = level.toUpperCase()
  if (normalized === 'ERROR' || normalized === 'CRITICAL') return 'error'
  if (normalized === 'WARNING' || normalized === 'WARN') return 'warn'
  if (normalized === 'INFO') return 'ok'
  return 'muted'
}

const cellBase = 'table-cell px-3.5 py-3.5 align-middle leading-[1.55] text-fg-2 first:pl-[18px] last:pr-[18px]'

export function LogsView() {
  const [queryInput, setQueryInput] = useState('')
  const [levelInput, setLevelInput] = useState('')
  const [applied, setApplied] = useState<AppliedFilters>({ q: '', level: '' })
  const [data, setData] = useState<LogsResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [reloadTick, setReloadTick] = useState(0)
  const [engineHealth, setEngineHealth] = useState<CacheHealthResponse['engines'] | null>(null)
  const [healthLoading, setHealthLoading] = useState(true)
  const [healthError, setHealthError] = useState('')

  useEffect(() => {
    let active = true
    setHealthLoading(true)
    setHealthError('')
    cacheApi
      .health()
      .then((response) => {
        if (active) setEngineHealth(response.engines ?? [])
      })
      .catch((err: unknown) => {
        if (active) setHealthError(err instanceof Error ? err.message : '读取引擎健康失败')
      })
      .finally(() => {
        if (active) setHealthLoading(false)
      })
    return () => {
      active = false
    }
  }, [reloadTick])

  useEffect(() => {
    let active = true
    setLoading(true)
    setError('')
    const params = new URLSearchParams({ q: applied.q, level: applied.level, limit: '200' })
    cacheApi
      .logs(params)
      .then((response) => {
        if (active) setData(response)
      })
      .catch((err: unknown) => {
        if (active) setError(err instanceof Error ? err.message : '读取服务日志失败')
      })
      .finally(() => {
        if (active) setLoading(false)
      })
    return () => {
      active = false
    }
  }, [applied, reloadTick])

  const hasFilters = Boolean(applied.q) || Boolean(applied.level)
  const resetDisabled = !hasFilters && !queryInput && !levelInput

  const resetFilters = () => {
    setQueryInput('')
    setLevelInput('')
    setApplied({ q: '', level: '' })
  }

  return (
    <div className="animate-view-in">
      <PageHeader
        eyebrow="SERVICE LOGS"
        title="服务日志"
        description="查看服务运行日志，按级别或关键字快速定位问题。"
      >
        <span className="inline-flex h-[25px] items-center rounded-full bg-white/6 px-2.5 text-xs leading-none font-medium tabular-nums whitespace-nowrap text-fg-2">
          {data ? `${count(data.total_loaded)} 条日志` : '—'}
        </span>
        <button
          type="button"
          className="btn btn-secondary"
          onClick={() => setReloadTick((value) => value + 1)}
          disabled={loading}
        >
          <RefreshCw size={15} className={loading ? 'animate-spin' : undefined} aria-hidden="true" />
          刷新
        </button>
      </PageHeader>

      <EngineHealthPanel items={engineHealth} loading={healthLoading} error={healthError} />

      <form
        className="mb-5"
        onSubmit={(event) => {
          event.preventDefault()
          setApplied({ q: queryInput.trim(), level: levelInput })
        }}
      >
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="relative flex min-w-[200px] flex-1 items-center max-md:basis-full">
            <Search size={15} className="pointer-events-none absolute left-3 z-[1] text-fg-3" aria-hidden="true" />
            <input
              type="search"
              className="field-control pr-8 pl-9 [&::-webkit-search-cancel-button]:hidden"
              value={queryInput}
              onChange={(event) => setQueryInput(event.target.value)}
              placeholder="按关键字筛选日志"
              aria-label="按关键字筛选日志"
            />
          </div>
          <select
            className="select field-control w-[150px] shrink-0 max-md:w-auto max-md:min-w-[130px] max-md:flex-1"
            value={levelInput}
            onChange={(event) => setLevelInput(event.target.value)}
            aria-label="日志级别"
          >
            <option value="">全部级别</option>
            <option value="ERROR">ERROR</option>
            <option value="WARNING">WARNING</option>
            <option value="INFO">INFO</option>
          </select>
          <button type="submit" className="btn btn-primary h-10 min-w-[76px] max-md:flex-1 max-md:basis-[92px]">
            筛选
          </button>
          <button
            type="button"
            className="btn btn-secondary h-10 min-w-[76px] gap-1.5 max-md:flex-1 max-md:basis-[92px]"
            onClick={resetFilters}
            disabled={resetDisabled}
          >
            <RotateCcw size={14} aria-hidden="true" />
            重置
          </button>
        </div>
      </form>

      <section className="border-t border-line pt-1">
        {error && data ? (
          <div
            className="my-3 flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
            role="alert"
          >
            <span>刷新失败：{error}。当前显示的是上一次的数据。</span>
          </div>
        ) : null}

        {error && !data ? (
          <ErrorState message={error} onRetry={() => setReloadTick((value) => value + 1)} />
        ) : data === null ? (
          <SkeletonRows rows={6} variant="table" />
        ) : data.items.length === 0 ? (
          <EmptyState
            icon={hasFilters ? <SearchX size={20} /> : <FileText size={20} />}
            title={hasFilters ? '没有符合条件的日志' : '暂无服务日志'}
            description={
              hasFilters
                ? '尝试更换关键字或日志级别，或清除当前筛选。'
                : '服务运行并产生日志后，会显示在这里。'
            }
            action={
              hasFilters ? (
                <button type="button" className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs" onClick={resetFilters}>
                  清除筛选条件
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-secondary h-8 gap-1.5 rounded-lg px-2.5 text-xs"
                  onClick={() => setReloadTick((value) => value + 1)}
                >
                  <RefreshCw size={14} aria-hidden="true" />
                  刷新
                </button>
              )
            }
          />
        ) : (
          <div
            className={cx(
              'overflow-x-auto transition-opacity duration-150',
              loading && 'opacity-60',
            )}
          >
            <table className="w-full min-w-[1040px] table-fixed border-collapse text-[13px]">
              <colgroup>
                <col className="w-[170px]" />
                <col className="w-[104px]" />
                <col className="w-[200px]" />
                <col className="w-[180px]" />
                <col />
              </colgroup>
              <thead>
                <tr>
                  {['时间', '级别', '模块', '事件', '详情'].map((head) => (
                    <th key={head} className="table-head px-3.5 py-3 text-left text-xs leading-[1.4] font-medium whitespace-nowrap text-fg-3 first:pl-[18px] last:pr-[18px]">
                      {head}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody className="[&>tr:last-child>td]:border-b-0">
                {data.items.map((item, index) => {
                  const level = (item.level ?? 'INFO').toUpperCase()
                  const tone = levelTone(level)
                  const style = LEVEL_STYLE[tone]
                  const detail = item.message || JSON.stringify(item)
                  return (
                    <tr key={`${item.timestamp ?? ''}-${index}`} className="transition-colors duration-150 hover:bg-white/[0.028]">
                      <td
                        className={cx(cellBase, 'font-mono text-xs whitespace-nowrap text-fg-3')}
                        title={formatDateTimeSeconds(item.timestamp)}
                      >
                        {formatDateTimeSeconds(item.timestamp)}
                      </td>
                      <td className={cx(cellBase, 'whitespace-nowrap')}>
                        <span className={cx('inline-flex items-center gap-1.5 font-mono text-[11px] font-medium tracking-[0.03em] whitespace-nowrap', style.text)}>
                          <i className={dotClass(style.tone)} aria-hidden="true" />
                          {level}
                        </span>
                      </td>
                      <td className={cellBase}>
                        <span className="block overflow-hidden font-mono text-xs text-ellipsis whitespace-nowrap text-fg-2" title={item.logger ?? ''}>
                          {item.logger || '—'}
                        </span>
                      </td>
                      <td className={cellBase}>
                        {item.event ? (
                          <code className="block overflow-hidden font-mono text-xs text-ellipsis whitespace-nowrap text-fg-2">
                            {item.event}
                          </code>
                        ) : (
                          <span className="text-fg-3">—</span>
                        )}
                      </td>
                      <td className={cx(cellBase, 'text-[12.5px]')}>
                        <span className="line-clamp-2 leading-[1.6] break-words" title={detail}>
                          {detail}
                        </span>
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </div>
  )
}
