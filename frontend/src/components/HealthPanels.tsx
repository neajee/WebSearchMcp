import { useEffect, useMemo, useState } from 'react'
import { Activity, Network, RotateCcw, Search, TriangleAlert, X } from 'lucide-react'
import { cacheApi } from '../api'
import type { ProxyGroupItem, ProxyGroupsResponse } from '../types'
import type { EngineHealthItem, ProxyHealthItem } from '../types'
import { EmptyState, SkeletonRows } from './EmptyState'
import { cx } from '../lib/dom'
import { count, formatMs, formatShortDate } from '../lib/format'

type EngineFilter = 'all' | 'issues' | 'blocked' | 'healthy'
type EngineSort = 'frequency' | 'failures' | 'success'

const SORT_OPTIONS: Array<{ id: EngineSort; label: string }> = [
  { id: 'frequency', label: '高频优先' },
  { id: 'failures', label: '失败最多' },
  { id: 'success', label: '成功最多' },
]

interface RateTone {
  dot: string
  text: string
  bar: string
}

function rateTone(rate: number): RateTone {
  if (rate >= 80) return { dot: 'bg-ok', text: 'text-[#a6dcc0]', bar: 'bg-ok' }
  if (rate >= 50) return { dot: 'bg-fg-3', text: 'text-fg-2', bar: 'bg-fg-3' }
  return { dot: 'bg-danger', text: 'text-[#f2a4a4]', bar: 'bg-danger' }
}

function SummaryStat({
  label,
  value,
  tone,
}: {
  label: string
  value: string
  tone?: 'ok' | 'danger' | 'muted'
}) {
  return (
    <div className="min-w-0">
      <div className="text-[11.5px] leading-normal text-fg-3">{label}</div>
      <div
        className={cx(
          'mt-1 font-mono text-[20px] leading-[1.2] font-medium tracking-[-0.035em] tabular-nums',
          tone === 'ok' ? 'text-[#a6dcc0]' : tone === 'danger' ? 'text-[#f2a4a4]' : 'text-fg',
        )}
      >
        {value}
      </div>
    </div>
  )
}

const CHART_HEIGHT = 200

function EngineBarChart({
  items,
  selected,
  onSelect,
}: {
  items: EngineHealthItem[]
  selected: string | null
  onSelect: (engine: string) => void
}) {
  const yMax = Math.max(1, ...items.map((item) => item.calls))
  const mid = Math.ceil(yMax / 2)
  const selectedItem = items.find((item) => item.engine === selected) ?? items[0] ?? null

  return (
    <div className="mt-3.5 border-t border-line pt-3.5">
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[11.5px] leading-normal text-fg-3">
          <span>调用次数构成</span>
          <span className="inline-flex items-center gap-1.5">
            <i className="size-2 rounded-[2px] bg-ok/85" aria-hidden="true" />
            成功
          </span>
          <span className="inline-flex items-center gap-1.5">
            <i className="size-2 rounded-[2px] bg-danger/85" aria-hidden="true" />
            失败
          </span>
        </div>
        <span className="text-[11px] text-fg-4">横向滚动查看全部 · 点击柱状查看详情</span>
      </div>

      <div className="mt-3.5 flex items-start gap-2.5">
        <div
          className="flex shrink-0 flex-col justify-between text-right font-mono text-[10.5px] leading-none text-fg-4"
          style={{ height: CHART_HEIGHT }}
          aria-hidden="true"
        >
          <span>{count(yMax)}</span>
          <span>{count(mid)}</span>
          <span>0</span>
        </div>

        <div className="min-w-0 flex-1 overflow-x-auto pb-2 [scrollbar-width:thin]">
          <div style={{ minWidth: `${Math.max(items.length * 72, 144)}px` }}>
            <div className="relative" style={{ height: CHART_HEIGHT }}>
              <div className="pointer-events-none absolute inset-0 flex flex-col justify-between" aria-hidden="true">
                <span className="border-t border-white/[0.055]" />
                <span className="border-t border-white/[0.055]" />
                <span className="border-t border-white/[0.055]" />
              </div>
              <div className="relative flex h-full items-end gap-[10px]">
                {items.map((item) => {
                  const total = item.successes + item.failures
                  const active = selectedItem?.engine === item.engine
                  const tooltip = `${item.engine}\n调用 ${count(item.calls)} · 成功 ${count(item.successes)} · 失败 ${count(item.failures)} · 被封 ${count(item.blocked)}\n成功率 ${item.success_rate.toFixed(1)}% · 平均 ${formatMs(item.avg_ms)}${item.last_error ? `\n最近错误 ${item.last_error}` : ''}`
                  return (
                    <button
                      type="button"
                      key={item.engine}
                      className={cx(
                        'group flex h-full w-[62px] shrink-0 cursor-pointer flex-col items-center justify-end rounded-md border-0 bg-transparent p-0 transition-opacity duration-150',
                        active ? 'opacity-100' : 'opacity-80 hover:opacity-100',
                      )}
                      onClick={() => onSelect(item.engine)}
                      title={tooltip}
                      aria-label={`${item.engine} 成功 ${item.successes} 失败 ${item.failures}`}
                    >
                      <span
                        className="mx-auto flex w-8 flex-col justify-end overflow-hidden rounded-t-[4px]"
                        style={{ height: `${Math.max(total > 0 ? 3 : 0, (total / yMax) * (CHART_HEIGHT - 4))}px` }}
                      >
                        {item.failures > 0 ? (
                          <i
                            className="block w-full bg-danger/80 transition-colors duration-150 group-hover:bg-danger"
                            style={{ height: `${(item.failures / Math.max(total, 1)) * 100}%` }}
                          />
                        ) : null}
                        {item.successes > 0 ? (
                          <i
                            className="block w-full bg-ok/80 transition-colors duration-150 group-hover:bg-ok"
                            style={{ height: `${(item.successes / Math.max(total, 1)) * 100}%` }}
                          />
                        ) : null}
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>

            <div className="mt-2 flex gap-[10px]">
              {items.map((item) => {
                const active = selectedItem?.engine === item.engine
                return (
                  <button
                    type="button"
                    key={item.engine}
                    className={cx(
                      'line-clamp-2 h-[32px] w-[62px] shrink-0 cursor-pointer overflow-hidden border-0 bg-transparent p-0 text-center text-[10px] leading-[1.35] break-words transition-colors duration-150 hover:text-fg',
                      active ? 'font-medium text-fg' : 'text-fg-3',
                    )}
                    onClick={() => onSelect(item.engine)}
                    title={item.engine}
                  >
                    {item.engine}
                  </button>
                )
              })}
            </div>
          </div>
        </div>
      </div>

      {selectedItem ? (
        <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1.5 border-t border-line pt-3 text-[11.5px] leading-normal text-fg-3">
          <span className="text-[12.5px] font-medium text-fg">{selectedItem.engine}</span>
          <span>
            调用 <b className="font-mono font-medium text-fg-2">{count(selectedItem.calls)}</b>
          </span>
          <span>
            成功 <b className="font-mono font-medium text-[#a6dcc0]">{count(selectedItem.successes)}</b>
          </span>
          <span>
            失败{' '}
            <b className={cx('font-mono font-medium', selectedItem.failures > 0 ? 'text-[#f2a4a4]' : 'text-fg-2')}>
              {count(selectedItem.failures)}
            </b>
          </span>
          {selectedItem.blocked > 0 ? (
            <span>
              被封 <b className="font-mono font-medium text-[#f2a4a4]">{count(selectedItem.blocked)}</b>
            </span>
          ) : null}
          <span>
            成功率 <b className={cx('font-mono font-medium', rateTone(selectedItem.success_rate).text)}>{selectedItem.success_rate.toFixed(1)}%</b>
          </span>
          <span>
            平均 <b className="font-mono font-medium text-fg-2">{formatMs(selectedItem.avg_ms)}</b>
          </span>
          {selectedItem.last_error ? (
            <span className="max-w-[220px] truncate font-mono text-[11px] text-fg-4" title={selectedItem.last_error}>
              最近错误 {selectedItem.last_error}
            </span>
          ) : null}
          {selectedItem.last_seen ? (
            <span className="ml-auto font-mono text-[10.5px] text-fg-4">最近 {formatShortDate(selectedItem.last_seen)}</span>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}

export function EngineHealthPanel({
  items,
  loading,
  error,
}: {
  items: EngineHealthItem[] | null
  loading: boolean
  error?: string
}) {
  const [query, setQuery] = useState('')
  const [filter, setFilter] = useState<EngineFilter>('all')
  const [sort, setSort] = useState<EngineSort>('frequency')
  const [selected, setSelected] = useState<string | null>(null)

  const allItems = items ?? []

  const summary = useMemo(() => {
    const calls = allItems.reduce((sum, item) => sum + (item.calls || 0), 0)
    const successes = allItems.reduce((sum, item) => sum + (item.successes || 0), 0)
    const issues = allItems.filter((item) => item.failures > 0 || item.blocked > 0).length
    const blockedEngines = allItems.filter((item) => item.blocked > 0).length
    return {
      calls,
      issues,
      blockedEngines,
      rate: calls ? Math.round((1000 * successes) / calls) / 10 : 0,
    }
  }, [allItems])

  const filtered = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase()
    const matches = allItems.filter((item) => {
      if (needle) {
        const haystack = `${item.engine} ${item.last_error ?? ''}`.toLocaleLowerCase()
        if (!haystack.includes(needle)) return false
      }
      if (filter === 'issues') return item.failures > 0 || item.blocked > 0
      if (filter === 'blocked') return item.blocked > 0
      if (filter === 'healthy') return item.failures === 0 && item.blocked === 0 && item.success_rate >= 95
      return true
    })
    return [...matches].sort((left, right) => {
      if (sort === 'failures') {
        return right.failures - left.failures || right.calls - left.calls || left.engine.localeCompare(right.engine)
      }
      if (sort === 'success') {
        return right.successes - left.successes || right.calls - left.calls || left.engine.localeCompare(right.engine)
      }
      return (
        Math.max(right.successes, right.failures) - Math.max(left.successes, left.failures) ||
        right.calls - left.calls ||
        left.engine.localeCompare(right.engine)
      )
    })
  }, [allItems, query, filter, sort])

  useEffect(() => {
    setSelected((current) =>
      current && filtered.some((item) => item.engine === current) ? current : (filtered[0]?.engine ?? null),
    )
  }, [filtered])

  const hasControls = Boolean(query.trim()) || filter !== 'all' || sort !== 'frequency'
  const resetControls = () => {
    setQuery('')
    setFilter('all')
    setSort('frequency')
  }

  return (
    <section className="mb-5 border-b border-line pb-5">
      <div className="mb-3 flex flex-wrap items-start justify-between gap-2">
        <div>
          <span className="eyebrow">ENGINE HEALTH / 14 DAYS</span>
          <h2 className="mt-1 mb-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">
            引擎健康
          </h2>
        </div>
        <span className="pt-0.5 text-xs whitespace-nowrap text-fg-3">近 14 天</span>
      </div>

      {error && !items ? (
        <div
          className="flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]"
          role="alert"
        >
          <TriangleAlert size={15} className="shrink-0" aria-hidden="true" />
          读取引擎健康失败：{error}
        </div>
      ) : loading && !items ? (
        <SkeletonRows rows={3} variant="table" />
      ) : !items || allItems.length === 0 ? (
        <EmptyState
          compact
          icon={<Activity size={18} />}
          title="暂无引擎健康样本"
          description="执行一次搜索后，这里会开始统计各引擎的成功率、平均耗时与被封次数。"
        />
      ) : (
        <>
          <div className="grid grid-cols-4 gap-4 border-y border-line py-3.5 max-sm:grid-cols-2 max-sm:gap-y-3">
            <SummaryStat label="统计引擎" value={count(allItems.length)} />
            <SummaryStat label="总调用" value={count(summary.calls)} />
            <SummaryStat
              label="整体成功率"
              value={`${summary.rate}%`}
              tone={summary.rate >= 80 ? 'ok' : summary.rate >= 50 ? undefined : 'danger'}
            />
            <SummaryStat
              label="异常 / 被封引擎"
              value={`${count(summary.issues)} / ${count(summary.blockedEngines)}`}
              tone={summary.issues > 0 ? 'danger' : 'ok'}
            />
          </div>

          <div className="mt-3.5 flex flex-wrap items-center gap-2.5">
            <div className="relative flex min-w-[180px] flex-1 items-center max-sm:basis-full">
              <Search size={14} className="pointer-events-none absolute left-3 text-fg-3" aria-hidden="true" />
              <input
                type="search"
                className="field-control h-9 pr-8 pl-9 text-[13px] [&::-webkit-search-cancel-button]:hidden"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder="搜索引擎或错误类型"
                aria-label="搜索引擎健康"
              />
              {query ? (
                <button
                  type="button"
                  className="absolute right-2 grid size-6 cursor-pointer place-items-center rounded-md bg-transparent text-fg-3 hover:bg-white/8 hover:text-fg"
                  onClick={() => setQuery('')}
                  aria-label="清空搜索"
                >
                  <X size={13} aria-hidden="true" />
                </button>
              ) : null}
            </div>
            <select
              className="select field-control h-9 w-[132px] shrink-0 text-[13px] max-sm:w-auto max-sm:min-w-[112px] max-sm:flex-1"
              value={filter}
              onChange={(event) => setFilter(event.target.value as EngineFilter)}
              aria-label="筛选引擎健康状态"
            >
              <option value="all">全部引擎</option>
              <option value="issues">仅异常</option>
              <option value="blocked">被封过</option>
              <option value="healthy">表现正常</option>
            </select>
            <div
              className="inline-flex shrink-0 items-center rounded-[9px] bg-white/[0.04] p-0.5"
              role="group"
              aria-label="引擎健康排序"
            >
              {SORT_OPTIONS.map((option) => (
                <button
                  type="button"
                  key={option.id}
                  className={cx(
                    'h-8 cursor-pointer rounded-[7px] border-0 px-2.5 text-xs whitespace-nowrap transition-colors duration-150',
                    sort === option.id
                      ? 'bg-white/[0.09] font-medium text-fg'
                      : 'bg-transparent text-fg-3 hover:text-fg-2',
                  )}
                  aria-pressed={sort === option.id}
                  onClick={() => setSort(option.id)}
                >
                  {option.label}
                </button>
              ))}
            </div>
            {hasControls ? (
              <button
                type="button"
                className="icon-btn size-9 rounded-[10px]"
                onClick={resetControls}
                aria-label="重置筛选与排序"
                title="重置筛选与排序"
              >
                <RotateCcw size={14} aria-hidden="true" />
              </button>
            ) : null}
          </div>

          {filtered.length ? (
            <>
              <div className="mt-1 flex items-center justify-between gap-2 text-[11.5px] text-fg-4">
                <span>顶部按{sort === 'failures' ? '失败次数' : sort === 'success' ? '成功次数' : '最高频的成功 / 失败次数'}排列</span>
                <span className="font-mono tabular-nums">显示 {count(filtered.length)} / {count(allItems.length)} 个引擎</span>
              </div>
              <EngineBarChart items={filtered} selected={selected} onSelect={setSelected} />
            </>
          ) : (
            <EmptyState
              compact
              icon={<Search size={18} />}
              title="没有匹配的引擎"
              description="调整关键词或状态筛选后重试。"
              action={
                hasControls ? (
                  <button type="button" className="btn btn-secondary h-8 rounded-lg px-2.5 text-xs" onClick={resetControls}>
                    清除筛选条件
                  </button>
                ) : undefined
              }
            />
          )}
        </>
      )}
    </section>
  )
}

function ProxyPie({ item }: { item: ProxyHealthItem }) {
  const size = 104
  const stroke = 10
  const radius = (size - stroke) / 2
  const circumference = 2 * Math.PI * radius
  const calls = Math.max(0, item.calls || 0)
  const successes = Math.max(0, Math.min(calls, item.successes ?? 0))
  const failures = Math.max(0, calls - successes)
  const successLength = calls > 0 ? (successes / calls) * circumference : 0
  const failureLength = calls > 0 ? (failures / calls) * circumference : 0
  const gap = successes > 0 && failures > 0 ? 2.2 : 0
  const name = item.kind === 'direct' ? '直连' : `代理 :${item.proxy}`

  return (
    <div className="flex min-w-0 flex-col items-center text-center">
      <div
        className="relative size-[104px] max-sm:size-[92px]"
        role="img"
        aria-label={`${name} 成功率 ${item.success_rate.toFixed(1)}%，调用 ${calls}，失败 ${failures}`}
      >
        <svg viewBox={`0 0 ${size} ${size}`} className="size-full -rotate-90">
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke="rgba(255,255,255,0.065)"
            strokeWidth={stroke}
          />
          {failures > 0 ? (
            <circle
              cx={size / 2}
              cy={size / 2}
              r={radius}
              fill="none"
              stroke="var(--color-danger)"
              strokeWidth={stroke}
              strokeDasharray={`${Math.max(0.5, failureLength - gap)} ${circumference - Math.max(0.5, failureLength - gap)}`}
              strokeDashoffset={-successLength}
            />
          ) : null}
          {successes > 0 ? (
            <circle
              cx={size / 2}
              cy={size / 2}
              r={radius}
              fill="none"
              stroke="var(--color-ok)"
              strokeWidth={stroke}
              strokeDasharray={`${Math.max(0.5, successLength - gap)} ${circumference - Math.max(0.5, successLength - gap)}`}
            />
          ) : null}
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <span
            className={cx(
              'font-mono text-[16px] leading-none font-medium tracking-[-0.04em] tabular-nums max-sm:text-[15px]',
              rateTone(item.success_rate).text,
            )}
          >
            {item.success_rate.toFixed(1)}%
          </span>
          <span className="mt-1 text-[10px] leading-none text-fg-4">成功率</span>
        </div>
      </div>
      <div className="mt-2.5 max-w-full truncate text-[12.5px] leading-normal font-medium text-fg" title={name}>
        {name}
      </div>
      <div className="mt-1 flex items-center justify-center gap-x-2.5 text-[11px] leading-normal whitespace-nowrap text-fg-3">
        <span>
          调用 <b className="font-mono font-medium text-fg-2">{count(calls)}</b>
        </span>
        <span>
          失败{' '}
          <b className={cx('font-mono font-medium', failures > 0 ? 'text-[#f2a4a4]' : 'text-fg-2')}>
            {count(failures)}
          </b>
        </span>
      </div>
      <div className="mt-0.5 font-mono text-[10.5px] leading-normal whitespace-nowrap text-fg-4">
        平均 {formatMs(item.avg_ms)}
      </div>
    </div>
  )
}

export function ProxyHealthPanel({
  items,
  loading,
  error,
  embedded = false,
}: {
  items: ProxyHealthItem[] | null
  loading: boolean
  error?: string
  embedded?: boolean
}) {
  return (
    <section
      className={cx(
        'flex min-w-0 flex-col',
        embedded ? 'h-full border-t border-line pt-4' : 'mb-5 border-b border-line pb-5',
      )}
    >
      <div className="mb-3 flex flex-wrap items-start justify-between gap-2">
        <div>
          <span className="eyebrow">PROXY HEALTH / 14 DAYS</span>
          <h2 className="mt-1 mb-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">
            代理健康
          </h2>
        </div>
        <div className="flex flex-wrap items-center gap-3 pt-0.5 text-xs text-fg-3">
          <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
            <i className="size-2 rounded-[2px] bg-ok/85" aria-hidden="true" />
            成功
          </span>
          <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
            <i className="size-2 rounded-[2px] bg-danger/85" aria-hidden="true" />
            失败
          </span>
          <span className="whitespace-nowrap text-fg-4">近 14 天</span>
        </div>
      </div>

      {error && !items ? (
        <div className="flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]" role="alert">
          <TriangleAlert size={15} className="shrink-0" aria-hidden="true" />
          读取代理健康失败：{error}
        </div>
      ) : loading && !items ? (
        <SkeletonRows rows={2} variant="table" />
      ) : items && items.length ? (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(100px,1fr))] gap-x-4 gap-y-6">
          {items.map((item) => (
            <ProxyPie key={item.proxy} item={item} />
          ))}
        </div>
      ) : (
        <EmptyState
          compact
          icon={<Network size={18} />}
          title="暂无代理样本"
          description="执行网页抓取后，这里会统计各代理的成功率、平均耗时与失败原因。"
        />
      )}
    </section>
  )
}

function GroupHealthPie({ group }: { group: ProxyGroupItem }) {
  const size = 96
  const stroke = 9
  const radius = (size - stroke) / 2
  const circumference = 2 * Math.PI * radius
  const total = group.nodes.length
  const alive = group.nodes.filter((node) => node.alive).length
  const failed = Math.max(0, total - alive)
  const rate = total > 0 ? (alive / total) * 100 : 0
  const successLength = total > 0 ? (alive / total) * circumference : 0
  const failureLength = total > 0 ? (failed / total) * circumference : 0
  const gap = alive > 0 && failed > 0 ? 2.2 : 0
  const delays = group.nodes.filter((node) => node.alive && node.delay_ms > 0).map((node) => node.delay_ms)
  const avgDelay = delays.length ? Math.round(delays.reduce((sum, value) => sum + value, 0) / delays.length) : 0
  const title = `${group.label}：${alive}/${total} 节点存活${group.now ? `，当前 ${group.now}` : ''}`

  return (
    <div className="flex min-w-0 flex-col items-center text-center" title={title}>
      <div
        className="relative size-[96px] max-sm:size-[88px]"
        role="img"
        aria-label={`${group.label} 存活率 ${rate.toFixed(0)}%，${alive}/${total} 节点`}
      >
        <svg viewBox={`0 0 ${size} ${size}`} className="size-full -rotate-90">
          <circle cx={size / 2} cy={size / 2} r={radius} fill="none" stroke="rgba(255,255,255,0.065)" strokeWidth={stroke} />
          {failureLength > 0 ? (
            <circle
              cx={size / 2}
              cy={size / 2}
              r={radius}
              fill="none"
              stroke="var(--color-danger)"
              strokeWidth={stroke}
              strokeDasharray={`${Math.max(0.5, failureLength - gap)} ${circumference - Math.max(0.5, failureLength - gap)}`}
              strokeDashoffset={-successLength}
            />
          ) : null}
          {successLength > 0 ? (
            <circle
              cx={size / 2}
              cy={size / 2}
              r={radius}
              fill="none"
              stroke="var(--color-ok)"
              strokeWidth={stroke}
              strokeDasharray={`${Math.max(0.5, successLength - gap)} ${circumference - Math.max(0.5, successLength - gap)}`}
            />
          ) : null}
        </svg>
        <div className="absolute inset-0 flex flex-col items-center justify-center">
          <span className={cx('font-mono text-[16px] leading-none font-medium tracking-[-0.04em] tabular-nums', rateTone(rate).text)}>
            {rate.toFixed(0)}%
          </span>
          <span className="mt-1 text-[10px] leading-none text-fg-4">存活率</span>
        </div>
      </div>
      <div className="mt-2.5 max-w-full truncate text-[12.5px] leading-normal font-medium text-fg" title={group.label}>
        {group.label}
      </div>
      <div className="mt-1 flex items-center justify-center gap-x-2.5 text-[11px] leading-normal whitespace-nowrap text-fg-3">
        <span>存活 <b className="font-mono font-medium text-fg-2">{alive}/{total}</b></span>
        {failed > 0 ? <span>异常 <b className="font-mono font-medium text-[#f2a4a4]">{failed}</b></span> : null}
      </div>
      <div className="mt-0.5 max-w-full truncate font-mono text-[10.5px] leading-normal text-fg-4">
        {group.now ? `当前 ${group.now}` : total === 0 ? '暂无节点' : avgDelay > 0 ? `平均 ${avgDelay}ms` : group.name}
      </div>
    </div>
  )
}

export function ProxyGroupHealthPanel({
  embedded = false,
  refreshKey = 0,
}: {
  embedded?: boolean
  refreshKey?: number
}) {
  const [data, setData] = useState<ProxyGroupsResponse | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')

  useEffect(() => {
    let active = true
    const load = async () => {
      try {
        const result = await cacheApi.proxyGroups()
        if (active) {
          setData(result)
          setError('')
        }
      } catch (cause) {
        if (active) setError(cause instanceof Error ? cause.message : '读取 IP 组健康失败')
      } finally {
        if (active) setLoading(false)
      }
    }
    setLoading(true)
    void load()
    const timer = window.setInterval(() => void load(), 20000)
    return () => {
      active = false
      window.clearInterval(timer)
    }
  }, [refreshKey])

  const groups = data?.groups ?? []
  return (
    <section className={cx('flex min-w-0 flex-col', embedded ? 'h-full border-t border-line pt-4' : 'mb-5 border-b border-line pb-5')}>
      <div className="mb-3 flex flex-wrap items-start justify-between gap-2">
        <div>
          <span className="eyebrow">IP GROUPS / LIVE HEALTH</span>
          <h2 className="mt-1 mb-0 text-[15.5px] leading-[1.4] font-semibold tracking-[-0.015em]">代理健康</h2>
        </div>
        <div className="flex flex-wrap items-center gap-3 pt-0.5 text-xs text-fg-3">
          <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
            <i className="size-2 rounded-[2px] bg-ok/85" aria-hidden="true" />
            存活
          </span>
          <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
            <i className="size-2 rounded-[2px] bg-danger/85" aria-hidden="true" />
            异常
          </span>
          <span className="whitespace-nowrap text-fg-4">实时 · 20s 刷新</span>
        </div>
      </div>
      {error && !data ? (
        <div className="flex items-center gap-2.5 rounded-[10px] bg-danger/10 px-3.5 py-2.5 text-[13px] leading-normal text-[#f3b0b0]" role="alert">
          <TriangleAlert size={15} className="shrink-0" aria-hidden="true" />
          读取代理健康失败：{error}
        </div>
      ) : loading && !data ? (
        <SkeletonRows rows={2} variant="table" />
      ) : groups.length ? (
        <div className="grid flex-1 grid-cols-[repeat(auto-fit,minmax(96px,1fr))] content-center gap-x-4 gap-y-6">
          {groups.map((group) => (
            <GroupHealthPie key={group.name} group={group} />
          ))}
        </div>
      ) : (
        <EmptyState
          compact
          icon={<Network size={18} />}
          title="暂无 IP 组"
          description="在“设置 → 抓取代理”中导入订阅并启用代理核心后显示。"
        />
      )}
    </section>
  )
}
